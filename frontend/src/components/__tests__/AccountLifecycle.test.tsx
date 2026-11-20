import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { DeactivateAccountSection } from '../account/DeactivateAccountSection';
import { EmailChangeSection } from '../account/EmailChangeSection';
import { clearSession, loadSession, saveSession } from '../../lib/storage';
import { AccountSuspendedPage } from '../../pages/auth/AccountSuspendedPage';
import { LoginPage } from '../../pages/auth/LoginPage';
import type { UserView } from '../../types/api';

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'lan@example.com',
    name: 'Nguyễn Lan',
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
    ...overrides,
  };
}

describe('Finding 8 Account Lifecycle (EmailChangeSection, DeactivateAccountSection, Auth & Login)', () => {
  beforeEach(() => {
    clearSession();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearSession();
  });

  it('EmailChangeSection validates same-as-current locally, submits request, renders pending banner, and cancels', async () => {
    saveSession('user-jwt', 3600);
    const pendingUser = makeUser({
      pending_email_change: {
        pending_email: 'lan.new@example.com',
        requested_at: '2026-11-17T08:00:00Z',
        expires_at: '2026-11-18T08:00:00Z',
      },
    });
    let currentUser = makeUser();
    const requestBodies: unknown[] = [];
    let cancelled = false;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/me' && method === 'GET') {
        return new Response(JSON.stringify(currentUser), { status: 200 });
      }
      if (url === '/api/v1/me/email-change' && method === 'POST') {
        requestBodies.push(JSON.parse(String(init?.body || '{}')));
        currentUser = pendingUser;
        return new Response(
          JSON.stringify({
            message: 'Đã gửi liên kết xác nhận đổi email.',
            user: pendingUser,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/email-change' && method === 'DELETE') {
        cancelled = true;
        currentUser = makeUser();
        return new Response(JSON.stringify(currentUser), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <AuthProvider>
        <MemoryRouter>
          <EmailChangeSection />
        </MemoryRouter>
      </AuthProvider>,
    );

    const emailInput = await screen.findByLabelText(/Địa chỉ email mới/);
    const pwInput = screen.getByLabelText(/Mật khẩu hiện tại/);

    // Same-as-current validation rejects locally without calling POST
    fireEvent.change(emailInput, { target: { value: 'lan@example.com' } });
    fireEvent.change(pwInput, { target: { value: 'secret123' } });
    fireEvent.click(screen.getByRole('button', { name: 'Gửi liên kết xác nhận' }));

    expect(await screen.findByText(/Email mới phải khác địa chỉ email hiện tại/)).toBeInTheDocument();
    expect(requestBodies).toHaveLength(0);

    // Valid new email submits and displays pending banner
    fireEvent.change(emailInput, { target: { value: 'lan.new@example.com' } });
    fireEvent.click(screen.getByRole('button', { name: 'Gửi liên kết xác nhận' }));

    expect(await screen.findByText('lan.new@example.com')).toBeInTheDocument();
    expect(requestBodies).toEqual([
      { current_password: 'secret123', new_email: 'lan.new@example.com' },
    ]);

    // Cancel pending email change
    fireEvent.click(screen.getByRole('button', { name: 'Hủy yêu cầu' }));
    await waitFor(() => {
      expect(cancelled).toBe(true);
    });
    expect(screen.queryByText('lan.new@example.com')).toBeNull();
  });

  it('DeactivateAccountSection handles last-admin inline error and deactivates -> logs out -> navigates to /login', async () => {
    saveSession('user-jwt', 3600);
    let failFirst = true;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser({ role: 'admin' })), { status: 200 });
      }
      if (url === '/api/v1/me/deactivate' && init?.method === 'POST') {
        if (failFirst) {
          failFirst = false;
          return new Response(
            JSON.stringify({ error: 'cannot_deactivate_last_admin', description: 'Last admin' }),
            { status: 409 },
          );
        }
        return new Response(JSON.stringify({ message: 'Tài khoản đã được đóng.' }), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/me']}>
          <Routes>
            <Route path="/me" element={<DeactivateAccountSection />} />
            <Route path="/login" element={<LoginPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    const openBtn = await screen.findByRole('button', { name: 'Đóng tài khoản' });
    fireEvent.click(openBtn);

    const modalPw = screen.getByLabelText(/Mật khẩu hiện tại/);
    const modalReason = screen.getByLabelText(/Lý do đóng tài khoản/);
    fireEvent.change(modalPw, { target: { value: 'adminpass' } });
    fireEvent.change(modalReason, { target: { value: 'Chuyển công tác' } });

    fireEvent.click(screen.getByRole('button', { name: 'Xác nhận đóng tài khoản' }));
    expect(await screen.findByText(/Admin hoạt động cuối cùng/)).toBeInTheDocument();
    expect(loadSession()?.accessToken).toBe('user-jwt');

    // Retry when backend allows deactivation
    fireEvent.click(screen.getByRole('button', { name: 'Xác nhận đóng tài khoản' }));

    expect(
      await screen.findByText(/Tài khoản của bạn đã được đóng\. Các phiên đăng nhập đã bị thu hồi/i),
    ).toBeInTheDocument();
    expect(loadSession()).toBeNull();
  });

  it('LoginPage handles account_deactivated cleanly and AccountSuspendedPage distinguishes deactivated state', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/login') {
        return new Response(
          JSON.stringify({ error: 'account_deactivated', description: 'Closed' }),
          { status: 403 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { unmount } = render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/login']}>
          <Routes>
            <Route path="/login" element={<LoginPage />} />
            <Route path="/account-suspended" element={<AccountSuspendedPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    fireEvent.change(screen.getByLabelText(/Email/), { target: { value: 'closed@example.com' } });
    fireEvent.change(screen.getByLabelText(/Mật khẩu/), { target: { value: 'pw123456' } });
    fireEvent.click(screen.getByRole('button', { name: 'Đăng nhập' }));

    expect(await screen.findByText(/Tài khoản đã được đóng và không thể đăng nhập lại/)).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Tài khoản tạm khóa' })).toBeNull();
    unmount();

    // AccountSuspendedPage renders closed copy if navigated with deactivated state
    render(
      <AuthProvider>
        <MemoryRouter
          initialEntries={[{ pathname: '/account-suspended', state: { accountDeactivated: true } }]}
        >
          <Routes>
            <Route path="/account-suspended" element={<AccountSuspendedPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );
    expect(screen.getByRole('heading', { name: 'Tài khoản đã được đóng' })).toBeInTheDocument();
  });
});
