import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { AuthProvider } from '@/context/AuthContext';
import { clearSession, saveSession } from '@/lib/storage';
import { AppShell } from './AppShell';

function renderShell(pathname = '/events') {
  return render(
    <MemoryRouter initialEntries={[pathname]}>
      <AuthProvider>
        <AppShell>
          <button type="button">Nội dung</button>
        </AppShell>
      </AuthProvider>
    </MemoryRouter>,
  );
}

describe('Phase 3 application shell', () => {
  beforeEach(() => {
    clearSession();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearSession();
  });

  it('places the skip link first and replaces the EventHub brand with the FCAJ logo', () => {
    renderShell();

    const focusable = document.querySelectorAll('a[href], button:not([disabled])');
    expect(focusable[0]).toBe(screen.getByRole('link', { name: 'Chuyển đến nội dung chính' }));
    expect(screen.getByRole('link', { name: 'Trang chủ FCAJ' })).toHaveAttribute(
      'href',
      '/',
    );
    expect(screen.getByRole('img', { name: 'AWS First Cloud AI Journey Đà Nẵng' })).toBeInTheDocument();
    expect(screen.queryByText('EventHub')).not.toBeInTheDocument();
  });

  it('renders the resolved public navigation and hides FAQ while no FAQ content exists', () => {
    renderShell();

    expect(screen.getAllByRole('link', { name: 'Sự kiện' })[0]).toHaveAttribute(
      'aria-current',
      'page',
    );
    expect(screen.getAllByRole('link', { name: 'Nộp bài Speaker' })[0]).toHaveAttribute(
      'href',
      '/events?tab=cfp',
    );
    expect(screen.queryByRole('link', { name: 'FAQ' })).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Đăng nhập' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Tạo tài khoản' })).toBeInTheDocument();
  });

  it('uses exact bottom-navigation matching and guest login destinations', () => {
    renderShell('/me/registrations');

    const quickNav = screen.getByRole('navigation', { name: 'Điều hướng nhanh' });
    expect(quickNav).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Vé QR' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('link', { name: 'Vé QR' })).toHaveAttribute(
      'href',
      '/login?next=%2Fme%2Fparticipations',
    );
    expect(screen.getByRole('link', { name: 'Cá nhân' })).not.toHaveAttribute(
      'aria-current',
    );
  });

  it.each(['/events/event-1', '/events/event-1/apply', '/admin/events', '/me/participations/p-1/ticket'])(
    'hides the bottom navigation on %s',
    (pathname) => {
      renderShell(pathname);
      expect(screen.queryByRole('navigation', { name: 'Điều hướng nhanh' })).not.toBeInTheDocument();
    },
  );

  it('opens the mobile Sheet with the keyboard, closes on Escape, and restores focus', async () => {
    const user = userEvent.setup();
    renderShell();
    const trigger = screen.getByRole('button', { name: 'Mở menu điều hướng' });

    trigger.focus();
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('dialog')).toBeInTheDocument();

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(trigger).toHaveFocus();
  });

  it('does not expose admin chrome to a non-admin on an admin URL', async () => {
    saveSession('user-token', 3600);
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

    expect(screen.queryByRole('complementary', { name: 'Điều hướng quản trị' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Mở điều hướng quản trị' })).not.toBeInTheDocument();
  });

  it('keeps Vé của tôi inactive on participation routes', async () => {
    saveSession('user-token', 3600);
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

    renderShell('/me/participations');
    const ticketsLink = await screen.findByRole('link', { name: 'Vé của tôi' });
    expect(ticketsLink).not.toHaveAttribute('aria-current');
    expect(screen.getByRole('link', { name: 'Vé QR' })).toHaveAttribute('aria-current', 'page');
  });

  it('shows the QR shortcut in the admin mobile header', async () => {
    saveSession('admin-token', 3600);
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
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
      ),
    );

    renderShell('/admin/events');

    expect(await screen.findByRole('link', { name: 'Quét QR' })).toHaveAttribute(
      'href',
      '/admin/check-in',
    );
  });
});
