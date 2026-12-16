import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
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
    avatar_version: '0',
    avatar: null,
    pending_email_change: null,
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
      complete: false,
      missing_fields: [],
    },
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
    avatar_version: '0',
    avatar: null,
    pending_email_change: null,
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
      complete: false,
      missing_fields: [],
    },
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
    clearCsrfToken();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('adds Settings link to admin sidebar and enforces RequireAdmin on /admin/settings', async () => {
    setCsrfToken('csrf-admin');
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

    const sidebar = await screen.findByRole('complementary', { name: /Admin navigation/i });
    const settingsLink = within(sidebar).getByRole('link', { name: /^Settings$/i });
    expect(settingsLink).toHaveAttribute('href', '/admin/settings');
    expect(
      await screen.findByRole('switch', {
        name: 'Require email verification for password recovery',
      }),
    ).toHaveAttribute('aria-checked', 'true');
    adminRender.unmount();

    // Non-admin visiting /admin/settings is blocked by RequireAdmin
    setCsrfToken('csrf-user');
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

    expect(await screen.findByText(/Access denied/i)).toBeInTheDocument();
  });

  it('shows load error without fake defaults on GET failure and recovers on retry', async () => {
    setCsrfToken('csrf-admin');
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
              description: 'Database temporarily unavailable.',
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

    expect(await screen.findByText(/Could not load settings/i)).toBeInTheDocument();
    // Never renders fake default switches while failed!
    expect(screen.queryByRole('switch')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

    const resetSwitch = await screen.findByRole('switch', {
      name: 'Require email verification for password recovery',
    });
    expect(resetSwitch).toHaveAttribute('aria-checked', 'false');
    expect(
      screen.getByRole('switch', { name: 'Require email verification to receive event notifications' }),
    ).toHaveAttribute('aria-checked', 'true');
  });

  it('toggles each setting independently with single-field PATCH, keyboard focusability, duplicate-submit guard, and audit display', async () => {
    setCsrfToken('csrf-admin');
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
      name: 'Require email verification for password recovery',
    });
    const eventSwitch = screen.getByRole('switch', {
      name: 'Require email verification to receive event notifications',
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
      screen.getByText(/anyone who controls a registered email address can reset the password of that account/i),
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
    expect(screen.getByText('Saving...')).toBeInTheDocument();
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
    expect(resetSwitch).toHaveAccessibleDescription(/Updated .* to/i);
    expect(eventSwitch).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByText(/Recent changes/i)).toBeInTheDocument();
    expect(screen.getByText(/Last updated:/i)).toBeInTheDocument();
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
    setCsrfToken('csrf-admin');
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
            description: 'Unable to update the policy.',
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
      name: 'Require email verification for password recovery',
    });
    const eventSwitch = screen.getByRole('switch', {
      name: 'Require email verification to receive event notifications',
    });

    fireEvent.click(resetSwitch);

    const errorAlert = await screen.findByRole('alert');
    expect(errorAlert).toHaveTextContent(/Could not save settings/i);
    expect(resetSwitch).toHaveAccessibleDescription(/Could not save settings/i);
    expect(resetSwitch).toHaveAttribute('aria-checked', 'true');
    expect(eventSwitch).toHaveAttribute('aria-checked', 'false');
    expect(screen.queryByText(/Updated ".+" to/i)).not.toBeInTheDocument();
  });

  it('reconciles AdminUserDetailPage manual verification notice with live policy and links to /admin/settings', async () => {
    setCsrfToken('csrf-admin');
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
      last_login_at: null,
      email_verified_at: '2026-11-10T03:00:00Z',
      email_ownership: { status: 'unproven', verified_at: null },
      verification: {
        status: 'verified',
        method: 'admin_manual',
        verified_at: '2026-11-10T03:00:00Z',
      },
      avatar_version: '0',
      avatar: null,
      deactivated_at: null,
      pending_email_change: null,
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
        complete: false,
        missing_fields: [],
      },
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
        cancelled_after_approval: 0,
        admin_revoked: 0,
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
        screen.getByText(/password reset by email currently does not require email ownership verification/i),
      ).toBeInTheDocument();
    });
    expect(
      screen.getByText(/event notification emails currently require email ownership verification/i),
    ).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Settings' })).toHaveAttribute(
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
        /Email ownership verification is currently required for both password recovery and event notification emails/i,
      expectedNotificationNote:
        /The current policy requires verified email ownership for event notifications/i,
    },
    {
      label: 'OFF / ON',
      policy: {
        require_email_ownership_for_password_reset: false,
        require_email_ownership_for_event_emails: true,
        require_mfa_for_admins: false,
      },
      expectedSummary:
        /Email ownership verification is still required for event notification emails, but not for password recovery/i,
      expectedNotificationNote:
        /The current policy requires verified email ownership for event notifications/i,
    },
    {
      label: 'ON / OFF',
      policy: {
        require_email_ownership_for_password_reset: true,
        require_email_ownership_for_event_emails: false,
        require_mfa_for_admins: false,
      },
      expectedSummary:
        /Email ownership verification is still required for password recovery, but not for event notification emails/i,
      expectedNotificationNote:
        /Admins currently allow event notification email without verified email ownership/i,
    },
    {
      label: 'OFF / OFF',
      policy: {
        require_email_ownership_for_password_reset: false,
        require_email_ownership_for_event_emails: false,
        require_mfa_for_admins: false,
      },
      expectedSummary:
        /Email ownership verification is currently optional for both password recovery and event notification emails/i,
      expectedNotificationNote:
        /Admins currently allow event notification email without verified email ownership/i,
    },
  ])(
    'renders AccountPage EmailOwnershipSection & #notifications accurately for $label and preserves voluntary verification controls',
    async ({ policy, expectedSummary, expectedNotificationNote }) => {
      setCsrfToken('csrf-user');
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
        <MemoryRouter initialEntries={['/me/profile/notifications']}>
          <AuthProvider>
            <AccountPage />
          </AuthProvider>
        </MemoryRouter>,
      );

      expect(await screen.findByText(expectedSummary)).toBeInTheDocument();
      expect(screen.getByText(expectedNotificationNote)).toBeInTheDocument();
      expect(screen.getAllByText('Email ownership not verified').length).toBeGreaterThanOrEqual(
        1,
      );
      // Voluntary verification form stays visible & enabled in ALL 4 combinations (including OFF/OFF)
      const pwInput = screen.getByLabelText(/Current password to verify this request/i);
      const submitBtn = screen.getByRole('button', { name: /Send email ownership verification link/i });
      expect(pwInput).toBeEnabled();
      expect(submitBtn).toBeEnabled();
    },
  );

  it('shows warning on AccountPage policy load failure without claiming requirements are disabled and keeps voluntary verification working', async () => {
    setCsrfToken('csrf-user');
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
              description: 'Unable to read the policy.',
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
      <MemoryRouter initialEntries={['/me/profile/notifications']}>
        <AuthProvider>
          <AccountPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Could not load the applicable policy/i)).toBeInTheDocument();
    expect(screen.queryByText(/Email ownership verification is currently optional/i)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Send email ownership verification link/i })).toBeEnabled();

    const retryButtons = screen.getAllByRole('button', { name: 'Try again' });
    fireEvent.click(retryButtons[0]);

    expect(
      await screen.findByText(
        /Email ownership verification is currently required for both password recovery and event notification emails/i,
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
    expect(getFriendlyErrorMessage(err)).toBe('Select at least one setting to update.');
  });
});
