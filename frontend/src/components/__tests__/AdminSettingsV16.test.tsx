import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { clearSession, saveSession } from '../../lib/storage';
import { AdminSettingsPage } from '../../pages/admin/AdminSettingsPage';
import { AdminUserDetailPage } from '../../pages/admin/AdminUserDetailPage';
import { AccountPage } from '../../pages/me/AccountPage';
import type {
  AdminEmailOwnershipSettingsView,
  AdminUserDetailView,
  EmailOwnershipPolicyView,
  UserView,
} from '../../types/api';

function makeAdminUser(): UserView {
  return {
    id: 'admin-1',
    email: 'admin@example.com',
    name: 'Quản Trị Viên',
    role: 'admin',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T02:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T02:05:00Z' },
    verification: {
      status: 'verified',
      method: 'email_link',
      verified_at: '2026-11-01T02:05:00Z',
    },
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
  };
}

function makeUnprovenMember(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'member@example.com',
    name: 'Nguyễn Thành Viên',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-10T02:00:00Z',
    email_ownership: { status: 'unproven', verified_at: null },
    verification: {
      status: 'verified',
      method: 'admin_manual',
      verified_at: '2026-11-10T03:00:00Z',
    },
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

function makeAdminSettings(
  overrides: Partial<AdminEmailOwnershipSettingsView> = {},
): AdminEmailOwnershipSettingsView {
  return {
    require_email_ownership_for_password_reset: true,
    require_email_ownership_for_event_emails: true,
    require_mfa_for_admins: false,
    updated_at: null,
    updated_by_user_id: null,
    recent_audits: [],
    ...overrides,
  };
}

describe('v1.6 AdminSettingsPage, AdminUserDetailPage & AccountPage policy UX', () => {
  beforeEach(() => {
    clearSession();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('adds Cài đặt hệ thống link to admin sidebar and enforces RequireAdmin on /admin/settings', async () => {
    saveSession('admin-jwt', 3600);
    const adminMe = makeAdminUser();
    const initialSettings = makeAdminSettings();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url === '/api/v1/admin/settings/email-ownership') {
        return new Response(JSON.stringify(initialSettings), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    const adminRender = render(
      <MemoryRouter initialEntries={['/admin/settings']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    const sidebar = await screen.findByRole('complementary', { name: /Điều hướng quản trị/i });
    const settingsLink = within(sidebar).getByRole('link', { name: /Cài đặt hệ thống/i });
    expect(settingsLink).toHaveAttribute('href', '/admin/settings');
    expect(
      await screen.findByRole('switch', {
        name: 'Yêu cầu xác minh email khi khôi phục mật khẩu',
      }),
    ).toHaveAttribute('aria-checked', 'true');
    adminRender.unmount();

    // Non-admin visiting /admin/settings is blocked by RequireAdmin
    saveSession('user-jwt', 3600);
    const memberMe = makeUnprovenMember();
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(memberMe), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/settings']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Không có quyền truy cập/i)).toBeInTheDocument();
  });

  it('shows load error without fake defaults on GET failure and recovers on retry', async () => {
    saveSession('admin-jwt', 3600);
    const adminMe = makeAdminUser();
    let settingsAttempt = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url === '/api/v1/admin/settings/email-ownership') {
        settingsAttempt += 1;
        if (settingsAttempt <= 3) {
          return new Response(
            JSON.stringify({
              error: 'service_unavailable',
              description: 'DB tạm thời không khả dụng.',
            }),
            { status: 503, headers: { 'retry-after': '0' } },
          );
        }
        return new Response(
          JSON.stringify(
            makeAdminSettings({
              require_email_ownership_for_password_reset: false,
              require_email_ownership_for_event_emails: true,
              updated_at: '2026-11-16T08:00:00Z',
            }),
          ),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/settings']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/settings" element={<AdminSettingsPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Không tải được cài đặt hệ thống/i)).toBeInTheDocument();
    // Never renders fake default switches while failed!
    expect(screen.queryByRole('switch')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Thử lại' }));

    const resetSwitch = await screen.findByRole('switch', {
      name: 'Yêu cầu xác minh email khi khôi phục mật khẩu',
    });
    expect(resetSwitch).toHaveAttribute('aria-checked', 'false');
    expect(
      screen.getByRole('switch', { name: 'Yêu cầu xác minh email để nhận thông báo sự kiện' }),
    ).toHaveAttribute('aria-checked', 'true');
  });

  it('toggles each setting independently with single-field PATCH, keyboard focusability, duplicate-submit guard, and audit display', async () => {
    saveSession('admin-jwt', 3600);
    const adminMe = makeAdminUser();
    const patchBodies: Array<Record<string, unknown>> = [];
    let resolveFirstPatch!: (res: Response) => void;
    let patchCount = 0;

    let serverState = makeAdminSettings();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url === '/api/v1/admin/settings/email-ownership' && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify(serverState), { status: 200 });
      }
      if (url === '/api/v1/admin/settings/email-ownership' && init?.method === 'PATCH') {
        patchCount += 1;
        const body = JSON.parse(String(init.body ?? '{}')) as Record<string, unknown>;
        patchBodies.push(body);

        if (patchCount === 1) {
          return new Promise<Response>((resolve) => {
            resolveFirstPatch = resolve;
          });
        }

        serverState = makeAdminSettings({
          ...serverState,
          ...body,
          updated_at: '2026-11-16T09:15:00Z',
          updated_by_user_id: adminMe.id,
          recent_audits: [
            {
              id: 'aud-2',
              setting_key: 'require_email_ownership_for_event_emails',
              old_value: true,
              new_value: false,
              actor_user_id: adminMe.id,
              actor_name: adminMe.name,
              actor_email: adminMe.email,
              created_at: '2026-11-16T09:15:00Z',
            },
            ...serverState.recent_audits,
          ],
        });
        return new Response(JSON.stringify(serverState), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/settings']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/settings" element={<AdminSettingsPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const resetSwitch = await screen.findByRole('switch', {
      name: 'Yêu cầu xác minh email khi khôi phục mật khẩu',
    });
    const eventSwitch = screen.getByRole('switch', {
      name: 'Yêu cầu xác minh email để nhận thông báo sự kiện',
    });

    // Native <button type="button" role="switch"> semantics & descriptions
    expect(resetSwitch.tagName).toBe('BUTTON');
    expect(resetSwitch).toHaveAttribute('type', 'button');
    expect(resetSwitch).not.toHaveAttribute('tabindex', '-1');
    expect(resetSwitch).toHaveAttribute('aria-checked', 'true');
    expect(resetSwitch).toHaveAttribute('aria-describedby', 'setting-password-reset-desc');
    expect(eventSwitch).toHaveAttribute('aria-checked', 'true');
    expect(eventSwitch).toHaveAttribute('aria-describedby', 'setting-event-emails-desc');

    // Explicit security consequence text when password reset requirement is disabled
    expect(
      screen.getByText(/bất kỳ ai kiểm soát địa chỉ email đã đăng ký đều có thể đặt lại mật khẩu tài khoản đó/i),
    ).toBeInTheDocument();

    // Focus and trigger first toggle -> enters saving state, prevents duplicate submit, no optimistic flip
    resetSwitch.focus();
    expect(document.activeElement).toBe(resetSwitch);
    fireEvent.click(resetSwitch);

    await waitFor(() => {
      expect(patchCount).toBe(1);
    });
    expect(patchBodies[0]).toEqual({ require_email_ownership_for_password_reset: false });
    expect(resetSwitch).toBeDisabled();
    expect(resetSwitch).toHaveAttribute('aria-busy', 'true');
    expect(eventSwitch).toBeDisabled();
    expect(screen.getByText('Đang lưu...')).toBeInTheDocument();
    // Persisted aria-checked remains true until 200 OK
    expect(resetSwitch).toHaveAttribute('aria-checked', 'true');

    // Duplicate clicks while saving do not dispatch another PATCH
    fireEvent.click(resetSwitch);
    fireEvent.click(eventSwitch);
    expect(patchCount).toBe(1);

    // Resolve first PATCH with 200 OK
    serverState = makeAdminSettings({
      require_email_ownership_for_password_reset: false,
      require_email_ownership_for_event_emails: true,
      updated_at: '2026-11-16T09:10:00Z',
      updated_by_user_id: adminMe.id,
      recent_audits: [
        {
          id: 'aud-1',
          setting_key: 'require_email_ownership_for_password_reset',
          old_value: true,
          new_value: false,
          actor_user_id: adminMe.id,
          actor_name: adminMe.name,
          actor_email: adminMe.email,
          created_at: '2026-11-16T09:10:00Z',
        },
      ],
    });

    await act(async () => {
      resolveFirstPatch(new Response(JSON.stringify(serverState), { status: 200 }));
    });

    await waitFor(() => {
      expect(resetSwitch).toHaveAttribute('aria-checked', 'false');
    });
    expect(resetSwitch).not.toBeDisabled();
    expect(eventSwitch).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByText(/Lịch sử thay đổi gần đây/i)).toBeInTheDocument();
    expect(screen.getByText(/Cập nhật gần nhất:/i)).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/Asia\/Ho_Chi_Minh|\bUTC\b|GMT\+7|\bICT\b/);

    // Toggle second switch independently -> sends ONLY require_email_ownership_for_event_emails
    fireEvent.click(eventSwitch);
    await waitFor(() => {
      expect(patchCount).toBe(2);
    });
    expect(patchBodies[1]).toEqual({ require_email_ownership_for_event_emails: false });
    await waitFor(() => {
      expect(eventSwitch).toHaveAttribute('aria-checked', 'false');
    });
    expect(resetSwitch).toHaveAttribute('aria-checked', 'false');
  });

  it('keeps persisted switch state unchanged and shows destructive Alert when PATCH fails', async () => {
    saveSession('admin-jwt', 3600);
    const adminMe = makeAdminUser();
    const initial = makeAdminSettings({
      require_email_ownership_for_password_reset: true,
      require_email_ownership_for_event_emails: false,
    });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url === '/api/v1/admin/settings/email-ownership' && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify(initial), { status: 200 });
      }
      if (url === '/api/v1/admin/settings/email-ownership' && init?.method === 'PATCH') {
        return new Response(
          JSON.stringify({
            error: 'service_unavailable',
            description: 'Không thể cập nhật chính sách.',
          }),
          { status: 503 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/settings']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/settings" element={<AdminSettingsPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const resetSwitch = await screen.findByRole('switch', {
      name: 'Yêu cầu xác minh email khi khôi phục mật khẩu',
    });
    const eventSwitch = screen.getByRole('switch', {
      name: 'Yêu cầu xác minh email để nhận thông báo sự kiện',
    });

    fireEvent.click(resetSwitch);

    const errorAlert = await screen.findByRole('alert');
    expect(errorAlert).toHaveTextContent(/Không thể lưu cài đặt/i);
    expect(resetSwitch).toHaveAttribute('aria-checked', 'true');
    expect(eventSwitch).toHaveAttribute('aria-checked', 'false');
    expect(screen.queryByText(/Đã cập nhật/i)).not.toBeInTheDocument();
  });

  it('reconciles AdminUserDetailPage manual verification notice with live policy and links to /admin/settings', async () => {
    saveSession('admin-jwt', 3600);
    const adminMe = makeAdminUser();
    const detail: AdminUserDetailView = {
      id: 'user-det-v16',
      email: 'manual@example.com',
      name: 'Phạm Thủ Công',
      role: 'user',
      status: 'active',
      email_verified: true,
      created_at: '2026-11-10T02:00:00Z',
      status_reason: null,
      status_changed_at: null,
      deactivated_at: null,
      last_login_at: null,
      email_verified_at: '2026-11-10T03:00:00Z',
      email_ownership: { status: 'unproven', verified_at: null },
      verification: {
        status: 'verified',
        method: 'admin_manual',
        verified_at: '2026-11-10T03:00:00Z',
      },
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
      registration_count: 1,
      pending_application_count: 0,
      speaker_submission_count: 0,
      verification_audit: null,
      ownership_audit: null,
      attendance_summary: {
        checked_in_attendee_count: 0,
        checked_in_speaker_count: 0,
        tracked_completed_registered_count: 0,
        no_show_count: 0,
        last_checked_in_at: null,
      },
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url === '/api/v1/admin/users/user-det-v16') {
        return new Response(JSON.stringify(detail), { status: 200 });
      }
      if (url === '/api/v1/admin/settings/email-ownership') {
        return new Response(
          JSON.stringify(
            makeAdminSettings({
              require_email_ownership_for_password_reset: false,
              require_email_ownership_for_event_emails: true,
            }),
          ),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users/user-det-v16']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users/:userId" element={<AdminUserDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Phạm Thủ Công')).toBeInTheDocument();
    await waitFor(() => {
      expect(
        screen.getByText(/đặt lại mật khẩu qua email đang tắt yêu cầu chứng minh hộp thư/i),
      ).toBeInTheDocument();
    });
    expect(
      screen.getByText(/email thông báo sự kiện đang yêu cầu chứng minh hộp thư/i),
    ).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Cài đặt hệ thống' })).toHaveAttribute(
      'href',
      '/admin/settings',
    );
  });

  it.each<{
    label: string;
    policy: EmailOwnershipPolicyView;
    expectedSummary: RegExp;
    expectedNotificationNote: RegExp;
  }>([
    {
      label: 'ON / ON',
      policy: {
        require_email_ownership_for_password_reset: true,
        require_email_ownership_for_event_emails: true,
        require_mfa_for_admins: false,
      },
      expectedSummary:
        /Hiện tại cả khôi phục mật khẩu qua email và nhận email thông báo sự kiện đều yêu cầu chứng minh sở hữu hộp thư/i,
      expectedNotificationNote:
        /chính sách hiện tại đang yêu cầu chứng minh sở hữu hộp thư cho email thông báo sự kiện/i,
    },
    {
      label: 'OFF / ON',
      policy: {
        require_email_ownership_for_password_reset: false,
        require_email_ownership_for_event_emails: true,
        require_mfa_for_admins: false,
      },
      expectedSummary:
        /email thông báo sự kiện vẫn yêu cầu chứng minh sở hữu hộp thư, trong khi khôi phục mật khẩu qua email không bắt buộc/i,
      expectedNotificationNote:
        /chính sách hiện tại đang yêu cầu chứng minh sở hữu hộp thư cho email thông báo sự kiện/i,
    },
    {
      label: 'ON / OFF',
      policy: {
        require_email_ownership_for_password_reset: true,
        require_email_ownership_for_event_emails: false,
        require_mfa_for_admins: false,
      },
      expectedSummary:
        /khôi phục mật khẩu qua email vẫn yêu cầu chứng minh sở hữu hộp thư, trong khi email thông báo sự kiện không bắt buộc/i,
      expectedNotificationNote:
        /Quản trị viên hiện cho phép gửi email thông báo sự kiện ngay cả khi chưa chứng minh quyền sở hữu hộp thư/i,
    },
    {
      label: 'OFF / OFF',
      policy: {
        require_email_ownership_for_password_reset: false,
        require_email_ownership_for_event_emails: false,
        require_mfa_for_admins: false,
      },
      expectedSummary:
        /cả hai tính năng \(khôi phục mật khẩu qua email và email thông báo sự kiện\) đều không bắt buộc chứng minh sở hữu hộp thư/i,
      expectedNotificationNote:
        /Quản trị viên hiện cho phép gửi email thông báo sự kiện ngay cả khi chưa chứng minh quyền sở hữu hộp thư/i,
    },
  ])(
    'renders AccountPage EmailOwnershipSection & #notifications accurately for $label and preserves voluntary verification controls',
    async ({ policy, expectedSummary, expectedNotificationNote }) => {
      saveSession('user-jwt', 3600);
      const member = makeUnprovenMember();

      vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
        const url = typeof input === 'string' ? input : input.toString();
        if (url === '/api/v1/me') {
          return new Response(JSON.stringify(member), { status: 200 });
        }
        if (url === '/api/v1/me/notification-preferences') {
          return new Response(
            JSON.stringify({
              data: [{ type: 'event_published', email_enabled: true, consented_at: null }],
            }),
            { status: 200 },
          );
        }
        if (url === '/api/v1/me/email-ownership-policy') {
          return new Response(JSON.stringify(policy), { status: 200 });
        }
        return new Response('{}', { status: 404 });
      });

      render(
        <MemoryRouter initialEntries={['/me']}>
          <AuthProvider>
            <AccountPage />
          </AuthProvider>
        </MemoryRouter>,
      );

      expect(await screen.findByText(expectedSummary)).toBeInTheDocument();
      expect(screen.getByText(expectedNotificationNote)).toBeInTheDocument();
      expect(screen.getAllByText('Chưa chứng minh sở hữu hộp thư').length).toBeGreaterThanOrEqual(
        1,
      );
      // Voluntary verification form stays visible & enabled in ALL 4 combinations (including OFF/OFF)
      const pwInput = screen.getByLabelText(/Mật khẩu hiện tại để xác thực yêu cầu/i);
      const submitBtn = screen.getByRole('button', { name: /Gửi liên kết xác minh hộp thư/i });
      expect(pwInput).toBeEnabled();
      expect(submitBtn).toBeEnabled();
    },
  );

  it('shows warning on AccountPage policy load failure without claiming requirements are disabled and keeps voluntary verification working', async () => {
    saveSession('user-jwt', 3600);
    const member = makeUnprovenMember();
    let policyAttempts = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(member), { status: 200 });
      }
      if (url === '/api/v1/me/notification-preferences') {
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      }
      if (url === '/api/v1/me/email-ownership-policy') {
        policyAttempts += 1;
        if (policyAttempts <= 3) {
          return new Response(
            JSON.stringify({
              error: 'service_unavailable',
              description: 'Không đọc được chính sách.',
            }),
            { status: 503, headers: { 'retry-after': '0' } },
          );
        }
        return new Response(
          JSON.stringify({
            require_email_ownership_for_password_reset: true,
            require_email_ownership_for_event_emails: true,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/me']}>
        <AuthProvider>
          <AccountPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Không tải được chính sách áp dụng/i)).toBeInTheDocument();
    expect(screen.queryByText(/không bắt buộc chứng minh sở hữu hộp thư/i)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Gửi liên kết xác minh hộp thư/i })).toBeEnabled();

    const retryButtons = screen.getAllByRole('button', { name: 'Thử lại' });
    fireEvent.click(retryButtons[0]);

    expect(
      await screen.findByText(
        /Hiện tại cả khôi phục mật khẩu qua email và nhận email thông báo sự kiện đều yêu cầu chứng minh sở hữu hộp thư/i,
      ),
    ).toBeInTheDocument();
  });

  it('maps at_least_one_setting_required error code to friendly Vietnamese message', () => {
    const err = new ApiError({
      status: 400,
      code: 'validation_failed',
      description: 'Validation failed',
      errors: {
        body: [{ code: 'at_least_one_setting_required', message: 'Provide at least one setting' }],
      },
    });
    expect(getFriendlyErrorMessage(err)).toBe('Vui lòng chọn ít nhất một cài đặt để cập nhật.');
  });
});
