import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import globalCss from '../../styles/global.css?raw';
import { I18nProvider } from '../../i18n/I18nContext';
import { setCurrentLocale } from '../../i18n/localeStore';
import { ThemeProvider } from '../../context/ThemeContext';
import type { UserView } from '../../types/api';
import { AppShell } from './AppShell';

const srcTsxModules = import.meta.glob('/src/**/*.tsx', {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>;

const mockUseAuth = vi.fn();

vi.mock('../../context/AuthContext', () => ({
  useAuth: () => mockUseAuth(),
}));

const adminUser: UserView = {
  id: 'usr-admin-1',
  name: 'Admin Tester',
  email: 'admin@example.com',
  role: 'admin',
  status: 'active',
  email_verified: true,
  avatar_version: '0',
  avatar: null,
  verification: {
    status: 'verified',
    method: 'email_link',
    verified_at: '2026-10-01T00:00:00Z',
  },
  mfa_enabled: true,
  mfa_enabled_at: '2026-10-01T00:00:00Z',
  headline: null,
  default_speaker_bio: null,
  github_url: null,
  linkedin_url: null,
  website_url: null,
  created_at: '2026-10-01T00:00:00Z',
  email_ownership: { status: 'proven', verified_at: '2026-10-01T00:00:00Z' },
  pending_email_change: null,
};

describe('Mobile 375px Ergonomics, Native <dialog> Drawers, Responsive Tables & CSP Audit (Task 3)', () => {
  const originalMatchMedia = window.matchMedia;

  beforeEach(() => {
    window.localStorage.clear();
    setCurrentLocale('vi');
  });

  afterEach(() => {
    window.matchMedia = originalMatchMedia;
    vi.restoreAllMocks();
  });

  it('opens MobileNavDrawer <dialog> with Theme & Locale toggles, auto-closes on route change and desktop breakpoint', () => {
    const min769Listeners = new Set<(e: MediaQueryListEvent) => void>();
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addEventListener: (_: string, cb: (e: MediaQueryListEvent) => void) => {
        if (query === '(min-width: 769px)') min769Listeners.add(cb);
      },
      removeEventListener: (_: string, cb: (e: MediaQueryListEvent) => void) => {
        min769Listeners.delete(cb);
      },
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => true,
    }));

    mockUseAuth.mockReturnValue({
      user: adminUser,
      isAdmin: true,
      logout: vi.fn(),
    });

    render(
      <MemoryRouter initialEntries={['/events']}>
        <I18nProvider>
          <ThemeProvider>
            <AppShell>
              <Routes>
                <Route path="/events" element={<h1>Sự kiện</h1>} />
                <Route path="/me/participations" element={<h1>Tham gia của tôi</h1>} />
              </Routes>
            </AppShell>
          </ThemeProvider>
        </I18nProvider>
      </MemoryRouter>,
    );

    const openBtn = screen.getByRole('button', { name: 'Mở menu điều hướng' });
    expect(openBtn).toHaveAttribute('aria-expanded', 'false');

    fireEvent.click(openBtn);

    const drawer = document.getElementById(openBtn.getAttribute('aria-controls')!) as HTMLDialogElement;
    expect(drawer).toBeTruthy();
    expect(drawer.hasAttribute('open')).toBe(true);
    expect(drawer.hasAttribute('role')).toBe(false);
    expect(openBtn).toHaveAttribute('aria-expanded', 'true');

    // Inside drawer: Locale + Theme controls + Nav links
    expect(within(drawer).getByRole('button', { name: 'English' })).toBeInTheDocument();
    expect(within(drawer).getByRole('button', { name: 'Tối' })).toBeInTheDocument();
    expect(within(drawer).getByRole('link', { name: 'Khu vực quản trị' })).toBeInTheDocument();

    // Navigating closes drawer automatically
    fireEvent.click(within(drawer).getByRole('link', { name: 'Tham gia của tôi' }));
    expect(drawer.hasAttribute('open')).toBe(false);
    expect(screen.getByRole('heading', { name: 'Tham gia của tôi' })).toBeInTheDocument();

    // Reopen, then widen past 769px -> auto-closes via matchMedia listener
    fireEvent.click(openBtn);
    expect(drawer.hasAttribute('open')).toBe(true);
    act(() => {
      for (const cb of min769Listeners) {
        cb({ matches: true } as MediaQueryListEvent);
      }
    });
    expect(drawer.hasAttribute('open')).toBe(false);

    // Reopen, then light-dismiss via backdrop click
    fireEvent.click(openBtn);
    expect(drawer.hasAttribute('open')).toBe(true);
    fireEvent.click(drawer);
    expect(drawer.hasAttribute('open')).toBe(false);
  });

  it('opens AdminNavDrawer with all 10 live Admin links and auto-closes at min-width: 901px', () => {
    const min901Listeners = new Set<(e: MediaQueryListEvent) => void>();
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addEventListener: (_: string, cb: (e: MediaQueryListEvent) => void) => {
        if (query === '(min-width: 901px)') min901Listeners.add(cb);
      },
      removeEventListener: (_: string, cb: (e: MediaQueryListEvent) => void) => {
        min901Listeners.delete(cb);
      },
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => true,
    }));

    mockUseAuth.mockReturnValue({
      user: adminUser,
      isAdmin: true,
      logout: vi.fn(),
    });

    render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <I18nProvider>
          <ThemeProvider>
            <AppShell>
              <Routes>
                <Route path="/admin/events" element={<h1>Quản trị sự kiện</h1>} />
                <Route path="/admin/audit-logs" element={<h1>Nhật ký quản trị</h1>} />
              </Routes>
            </AppShell>
          </ThemeProvider>
        </I18nProvider>
      </MemoryRouter>,
    );

    const adminDrawerBtn = screen.getByRole('button', { name: 'Mở danh mục quản trị' });
    fireEvent.click(adminDrawerBtn);

    const adminDrawer = document.getElementById(
      adminDrawerBtn.getAttribute('aria-controls')!,
    ) as HTMLDialogElement;
    expect(adminDrawer).toBeTruthy();
    expect(adminDrawer.hasAttribute('open')).toBe(true);

    const adminLinks = within(adminDrawer).getAllByRole('link');
    expect(adminLinks).toHaveLength(10);
    expect(adminLinks.map((a) => a.getAttribute('href'))).toEqual([
      '/admin/events',
      '/admin/check-in',
      '/admin/registrations',
      '/admin/waitlist',
      '/admin/review',
      '/admin/users',
      '/admin/notifications',
      '/admin/settings',
      '/admin/health',
      '/admin/audit-logs',
    ]);

    act(() => {
      for (const cb of min901Listeners) {
        cb({ matches: true } as MediaQueryListEvent);
      }
    });
    expect(adminDrawer.hasAttribute('open')).toBe(false);
  });

  it('enforces zero JSX inline styles, responsive card classes on all 13 tables, and MWG drawer/CSS constraints', () => {
    const filesWithInlineStyle: string[] = [];
    let tableCount = 0;

    for (const [file, content] of Object.entries(srcTsxModules)) {
      if (file.endsWith('.test.tsx') || file.endsWith('.spec.tsx')) continue;
      if (/style=\{\{/.test(content)) {
        filesWithInlineStyle.push(file);
      }
      const tableMatches = content.match(/<table\b[^>]*>/g) ?? [];
      for (const tag of tableMatches) {
        tableCount += 1;
        expect(tag, `Missing .table-responsive-cards in ${file}`).toContain(
          'table-responsive-cards',
        );
      }
    }

    expect(filesWithInlineStyle).toEqual([]);
    expect(tableCount).toBe(13);

    expect(globalCss).not.toMatch(/html,\s*body\s*\{[^}]*overflow-x:\s*hidden/s);
    expect(globalCss).toContain('.drawer-dialog:modal');
    expect(globalCss).toContain('overscroll-behavior: contain;');
    expect(globalCss).toContain('.table-responsive-cards');
    expect(globalCss).not.toMatch(/\.drawer-dialog\s*\{[^}]*display:\s*(?:flex|block)/s);
  });
});
