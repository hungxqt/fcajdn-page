import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { RequireAdmin } from '../layout/Guards';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, getCachedCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AdminSettingsPage } from '../../pages/admin/AdminSettingsPage';
import { LoginPage } from '../../pages/auth/LoginPage';
import type { AdminEmailOwnershipSettingsView, UserView } from '../../types/api';
import { TotpMfaSection } from './TotpMfaSection';

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-mfa-1',
    email: 'admin@example.com',
    name: 'Quản Trị Viên',
    role: 'admin',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
    pending_email_change: null,
    avatar_version: '0',
    avatar: null,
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

const SAMPLE_CODES = [
  'K7M4P-9R2WT',
  '3N8QX-5B6YC',
  '9H2VD-4J7KL',
  '6P3WR-8F5MN',
  '2T9GB-7C4ZX',
  '5V6HJ-3Q8NP',
  '8M4KD-2W9RT',
  '4X7LP-6G3YB',
];

describe('Finding 19 Admin TOTP MFA, Two-Step Login, Recovery Codes & Admin Policy UX', () => {
  beforeEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
  });

  it('TotpMfaSection enrolls TOTP with QR + one-time recovery codes modal, retains session on 401 invalid_mfa_code, and disables 2FA', async () => {
    setCsrfToken('a.csrf-initial');
    let currentUser = makeUser({ mfa_enabled: false });

    const createObjectURL = vi.fn(() => 'blob:recovery-codes');
    const revokeObjectURL = vi.fn();
    Object.defineProperty(URL, 'createObjectURL', { value: createObjectURL, configurable: true });
    Object.defineProperty(URL, 'revokeObjectURL', { value: revokeObjectURL, configurable: true });
    const printSpy = vi.spyOn(window, 'print').mockImplementation(() => {});
    const writeTextSpy = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: writeTextSpy },
      configurable: true,
    });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const body = init?.body ? JSON.parse(String(init.body)) : {};

      if (url === '/api/v1/auth/csrf') {
        return new Response(JSON.stringify({ csrf_token: 'p.csrf-mock' }), { status: 200 });
      }
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(currentUser), { status: 200 });
      }
      if (url === '/api/v1/me/mfa/totp/setup') {
        return new Response(
          JSON.stringify({
            otpauth_uri:
              'otpauth://totp/EventHub:admin%40example.com?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&issuer=EventHub&algorithm=SHA1&digits=6&period=30',
            secret_base32: 'JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP',
            manual_entry_key: 'JBSW Y3DP EHPK 3PXP JBSW Y3DP EHPK 3PXP',
            issuer: 'EventHub',
            account_name: 'admin@example.com',
            algorithm: 'SHA1',
            digits: 6,
            period: 30,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/mfa/totp/enable') {
        if (body.code === '000000') {
          return new Response(
            JSON.stringify({
              error: 'invalid_mfa_code',
              description: 'Mã xác thực hai yếu tố hoặc mã khôi phục không đúng.',
            }),
            { status: 401 },
          );
        }
        currentUser = makeUser({
          mfa_enabled: true,
          mfa_enabled_at: '2026-11-20T01:00:00Z',
          mfa_recovery_codes_remaining: 2,
        });
        return new Response(
          JSON.stringify({
            expires_in: 86400,
            csrf_token: 'a.csrf-after-enable',
            user: currentUser,
            recovery_codes: SAMPLE_CODES,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/mfa/totp/disable') {
        currentUser = makeUser({ mfa_enabled: false, mfa_enabled_at: null });
        return new Response(
          JSON.stringify({
            expires_in: 86400,
            csrf_token: 'a.csrf-after-disable',
            user: currentUser,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter>
        <AuthProvider>
          <TotpMfaSection />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Not enabled')).toBeInTheDocument();

    expect(screen.queryByRole('button', { name: 'Start 2FA setup' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Set up 2FA' }));
    expect(screen.getByLabelText(/Current password/)).toHaveFocus();
    fireEvent.change(screen.getByLabelText(/Current password/), {
      target: { value: 'SecretPass123!' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Start 2FA setup' }));

    expect(await screen.findByText('JBSW Y3DP EHPK 3PXP JBSW Y3DP EHPK 3PXP')).toBeInTheDocument();
    const otpInput = screen.getByLabelText(/6-digit verification code/) as HTMLInputElement;
    expect(otpInput.getAttribute('autocomplete')).toBe('one-time-code');
    expect(otpInput.getAttribute('inputmode')).toBe('numeric');

    // Wrong 6-digit TOTP does NOT wipe the user's active session.
    fireEvent.change(otpInput, { target: { value: '000000' } });
    fireEvent.click(screen.getByRole('button', { name: /Verify & enable 2FA/ }));
    expect(
      await screen.findByText('The verification or recovery code is incorrect.'),
    ).toBeInTheDocument();
    expect(getCachedCsrfToken()).toBe('a.csrf-initial');

    // Valid code rotates session + CSRF, shows 8 recovery codes once, requires ack checkbox.
    fireEvent.change(screen.getByLabelText(/6-digit verification code/), {
      target: { value: '482910' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Verify & enable 2FA/ }));

    expect(await screen.findByText('K7M4P-9R2WT')).toBeInTheDocument();
    expect(getCachedCsrfToken()).toBe('a.csrf-after-enable');

    fireEvent.click(screen.getByRole('button', { name: 'Copy all' }));
    await waitFor(() => expect(writeTextSpy).toHaveBeenCalled());

    fireEvent.click(screen.getByRole('button', { name: 'Download .txt' }));
    expect(createObjectURL).toHaveBeenCalledTimes(1);
    expect(revokeObjectURL).toHaveBeenCalledWith('blob:recovery-codes');

    fireEvent.click(screen.getByRole('button', { name: 'Print codes' }));
    expect(printSpy).toHaveBeenCalledTimes(1);

    const finishBtn = screen.getByRole('button', { name: 'Done' });
    expect(finishBtn).toBeDisabled();
    fireEvent.click(screen.getByLabelText(/I have saved these recovery codes somewhere safe\./));
    expect(finishBtn).toBeEnabled();
    fireEvent.click(finishBtn);

    // Low recovery code warning alert rendered (<= 2 codes remaining).
    expect(await screen.findByText('Enabled')).toBeInTheDocument();
    expect(screen.getByText(/Running low on recovery codes/)).toBeInTheDocument();

    // Disable 2FA via recovery code modal.
    fireEvent.click(screen.getByRole('button', { name: 'Disable 2FA' }));
    fireEvent.change(screen.getByLabelText(/Current password/), {
      target: { value: 'SecretPass123!' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Use a recovery code instead' }));
    fireEvent.change(screen.getByLabelText(/Single-use recovery code/), {
      target: { value: 'K7M4P-9R2WT' },
    });
    fireEvent.click(
      within(screen.getByRole('dialog')).getByRole('button', { name: 'Disable 2FA' }),
    );

    expect(await screen.findByText('Not enabled')).toBeInTheDocument();
    expect(getCachedCsrfToken()).toBe('a.csrf-after-disable');
  });

  it('LoginPage transitions from password step to MFA step, handles invalid_mfa_code, and completes via recovery code', async () => {
    const mfaUser = makeUser({ mfa_enabled: true, mfa_recovery_codes_remaining: 7 });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const body = init?.body ? JSON.parse(String(init.body)) : {};

      if (url === '/api/v1/auth/csrf') {
        return new Response(JSON.stringify({ csrf_token: 'p.csrf-login' }), { status: 200 });
      }
      if (url === '/api/v1/me') {
        return new Response('{}', { status: 401 });
      }
      if (url === '/api/v1/auth/login') {
        return new Response(
          JSON.stringify({
            status: 'mfa_required',
            mfa_challenge_token: 'ch-token-123',
            expires_in: 300,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/auth/login/mfa') {
        if (body.code === '111111') {
          return new Response(
            JSON.stringify({
              error: 'invalid_mfa_code',
              description: 'Mã xác thực hai yếu tố hoặc mã khôi phục không đúng.',
            }),
            { status: 401 },
          );
        }
        return new Response(
          JSON.stringify({
            expires_in: 86400,
            csrf_token: 'a.csrf-mfa-login',
            user: mfaUser,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/login']}>
        <AuthProvider>
          <Routes>
            <Route path="/login" element={<LoginPage />} />
            <Route path="/events" element={<div>Events Landing</div>} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    fireEvent.change(screen.getByLabelText(/Email/), { target: { value: 'admin@example.com' } });
    fireEvent.change(screen.getByLabelText(/Password/), { target: { value: 'SecretPass123!' } });
    fireEvent.click(screen.getByRole('button', { name: 'Sign in' }));

    const mfaHeading = await screen.findByRole('heading', { name: 'Two-factor authentication (2FA)' });
    expect(mfaHeading).toHaveAttribute('tabindex', '-1');

    const codeInput = screen.getByLabelText(/6-digit verification code/) as HTMLInputElement;
    expect(codeInput.getAttribute('autocomplete')).toBe('one-time-code');
    expect(codeInput.getAttribute('inputmode')).toBe('numeric');

    // Wrong TOTP stays on Step 2 and clears input.
    fireEvent.change(codeInput, { target: { value: '111111' } });
    fireEvent.click(screen.getByRole('button', { name: 'Verify and sign in' }));
    expect(
      await screen.findByText('The verification or recovery code is incorrect.'),
    ).toBeInTheDocument();
    expect((screen.getByLabelText(/6-digit verification code/) as HTMLInputElement).value).toBe('');

    // Switch to recovery code and complete login.
    fireEvent.click(screen.getByRole('button', { name: 'Use a recovery code instead' }));
    fireEvent.change(screen.getByLabelText(/Single-use recovery code/), {
      target: { value: 'K7M4P-9R2WT' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Verify and sign in' }));

    expect(await screen.findByText('Events Landing')).toBeInTheDocument();
    expect(getCachedCsrfToken()).toBe('a.csrf-mfa-login');
  });

  it('AdminSettingsPage surfaces caller_mfa_required_first CTA and toggles require_mfa_for_admins; RequireAdmin blocks unenrolled admin', async () => {
    setCsrfToken('a.csrf-admin');
    const unenrolledAdmin = makeUser({ mfa_enabled: false });
    let settings = makeAdminSettings();
    let callerHasMfa = false;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/auth/csrf') {
        return new Response(JSON.stringify({ csrf_token: 'p.csrf-mock' }), { status: 200 });
      }
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify(callerHasMfa ? makeUser({ mfa_enabled: true }) : unenrolledAdmin),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/email-ownership-policy') {
        return new Response(
          JSON.stringify({
            require_email_ownership_for_password_reset: true,
            require_email_ownership_for_event_emails: true,
            require_mfa_for_admins: true,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/settings/email-ownership' && method === 'GET') {
        return new Response(JSON.stringify(settings), { status: 200 });
      }
      if (url === '/api/v1/admin/settings/email-ownership' && method === 'PATCH') {
        const body = JSON.parse(String(init?.body || '{}'));
        if (body.require_mfa_for_admins && !callerHasMfa) {
          return new Response(
            JSON.stringify({
              error: 'caller_mfa_required_first',
              description: 'Cần bật 2FA trước.',
            }),
            { status: 409 },
          );
        }
        settings = makeAdminSettings({
          require_mfa_for_admins: Boolean(body.require_mfa_for_admins),
          recent_audits: [
            {
              id: 'audit-1',
              setting_key: 'require_mfa_for_admins',
              old_value: false,
              new_value: true,
              actor_user_id: 'admin-1',
              actor_name: 'Quản Trị Viên',
              actor_email: 'admin@example.com',
              created_at: '2026-11-20T01:05:00Z',
            },
          ],
        });
        return new Response(JSON.stringify(settings), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    const settingsRender = render(
      <MemoryRouter>
        <AuthProvider>
          <AdminSettingsPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    const mfaSwitch = await screen.findByRole('switch', {
      name: /Require two-factor authentication \(2FA\) for admins/i,
    });
    expect(mfaSwitch).toHaveAttribute('aria-checked', 'false');

    fireEvent.click(mfaSwitch);
    const setupLink = await screen.findByRole('link', { name: 'Set up 2FA now' });
    expect(setupLink).toHaveAttribute('href', '/settings/notifications#mfa-security');

    callerHasMfa = true;
    fireEvent.click(mfaSwitch);
    expect(
      await screen.findByText(/Updated "Require two-factor authentication \(2FA\) for admins" to On/),
    ).toBeInTheDocument();
    settingsRender.unmount();

    // RequireAdmin blocks an unenrolled admin when policy requires MFA and offers /settings/notifications#mfa-security CTA.
    callerHasMfa = false;
    render(
      <MemoryRouter initialEntries={['/admin/settings']}>
        <AuthProvider>
          <Routes>
            <Route
              path="/admin/settings"
              element={
                <RequireAdmin>
                  <div>Admin Protected Content</div>
                </RequireAdmin>
              }
            />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(
      await screen.findByText(/Two-factor authentication \(2FA\) required/),
    ).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Set up 2FA now' })).toHaveAttribute(
      'href',
      '/settings/notifications#mfa-security',
    );
    expect(screen.queryByText('Admin Protected Content')).toBeNull();
  });
});
