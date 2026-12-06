import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { PrivacyPolicyPage } from '../../pages/public/PrivacyPolicyPage';
import { TermsOfServicePage } from '../../pages/public/TermsOfServicePage';
import { LoginPage } from '../../pages/auth/LoginPage';
import { RegisterPage } from '../../pages/auth/RegisterPage';
import { SecurityMethodsSection } from '../account/SecurityMethodsSection';
import { TotpMfaSection } from '../account/TotpMfaSection';
import type { UserView } from '../../types/api';

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-oidc-1',
    email: 'oidc@gmail.com',
    name: 'Oidc Tester',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-20T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-20T00:00:00Z' },
    verification: {
      status: 'verified',
      method: 'google_oauth',
      verified_at: '2026-11-20T00:00:00Z',
    },
    pending_email_change: null,
    avatar_version: '0',
    avatar: null,
    has_password: false,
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

describe('Google OIDC, unified step-up, passwordless management & public legal pages', () => {
  beforeEach(() => {
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
  });

  it('renders PrivacyPolicyPage and TermsOfServicePage publicly with cross-links', () => {
    const view1 = render(
      <MemoryRouter initialEntries={['/privacy']}>
        <Routes>
          <Route path="/privacy" element={<PrivacyPolicyPage />} />
          <Route path="/terms" element={<TermsOfServicePage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(screen.getByRole('heading', { level: 1, name: /Privacy Policy/i })).toBeInTheDocument();
    expect(
      screen.getByRole('heading', { level: 2, name: /3\. Google Sign-In/i }),
    ).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Terms of Service/i })).toHaveAttribute(
      'href',
      '/terms',
    );
    view1.unmount();

    render(
      <MemoryRouter initialEntries={['/terms']}>
        <Routes>
          <Route path="/terms" element={<TermsOfServicePage />} />
          <Route path="/privacy" element={<PrivacyPolicyPage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(
      screen.getByRole('heading', { level: 1, name: /Terms of Service/i }),
    ).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Privacy Policy/i })).toHaveAttribute(
      'href',
      '/privacy',
    );
  });

  it('LoginPage shows Continue with Google when enabled, displays oauth_error banner, and completes cookie-backed MFA challenge', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(
          JSON.stringify({
            authenticated: false,
            user: null,
            csrf_token: 'p.boot-oidc',
            google_oauth_enabled: true,
            mfa_pending: true,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/auth/login/mfa' && init?.method === 'POST') {
        const parsed = JSON.parse(String(init.body));
        expect(parsed.mfa_challenge_token).toBeUndefined();
        expect(parsed.code).toBe('123456');
        return new Response(
          JSON.stringify({
            csrf_token: 'a.mfa-session',
            user: makeUser({ mfa_enabled: true }),
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/login?oauth_error=link_required&mfa=pending']}>
        <AuthProvider>
          <Routes>
            <Route path="/login" element={<LoginPage />} />
            <Route path="/events" element={<div data-testid="events-landed">Events</div>} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(
      await screen.findByText(/An account with that email already exists/i),
    ).toBeInTheDocument();
    expect(await screen.findByLabelText(/6-digit verification code/i)).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText(/6-digit verification code/i), {
      target: { value: '123456' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Verify and sign in/i }));

    await waitFor(() => {
      expect(screen.getByTestId('events-landed')).toBeInTheDocument();
    });
  });

  it('RegisterPage renders Sign up with Google button when googleOAuthEnabled=true and links legal pages', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(
          JSON.stringify({
            authenticated: false,
            user: null,
            csrf_token: 'p.boot-reg',
            google_oauth_enabled: true,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/register']}>
        <AuthProvider>
          <RegisterPage />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('button', { name: /Sign up with Google/i })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Terms of Service/i })).toHaveAttribute(
      'href',
      '/terms',
    );
    expect(screen.getByRole('link', { name: /Privacy Policy/i })).toHaveAttribute(
      'href',
      '/privacy',
    );
  });

  it('SecurityMethodsSection protects last Google credential and sets initial password with StepUpModal', async () => {
    setCsrfToken('a.csrf-sec');
    let passwordlessUser = makeUser({ has_password: false });
    let setCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(
          JSON.stringify({
            authenticated: true,
            user: passwordlessUser,
            csrf_token: 'a.csrf-sec',
            google_oauth_enabled: true,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/security-methods') {
        return new Response(
          JSON.stringify({
            has_password: passwordlessUser.has_password,
            passkey_count: 0,
            mfa_enabled: false,
            google_oauth_enabled: true,
            google: {
              id: 'gid-1',
              provider: 'google',
              email: 'oidc@gmail.com',
              email_verified: true,
              hosted_domain: null,
              linked_at: '2026-11-20T00:00:00Z',
              last_authenticated_at: '2026-11-24T00:00:00Z',
            },
            can_remove_password: false,
            can_unlink_google: passwordlessUser.has_password,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/password/set' && init?.method === 'POST') {
        setCalls += 1;
        passwordlessUser = makeUser({ has_password: true });
        return new Response(
          JSON.stringify({
            csrf_token: 'a.csrf-after-pw',
            user: passwordlessUser,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/settings/notifications']}>
        <AuthProvider>
          <SecurityMethodsSection />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Google Sign-In is currently your only sign-in method/i)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Unlink Google/i })).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText(/^New password/i), {
      target: { value: 'StrongNewPassword123!' },
    });
    fireEvent.change(screen.getByLabelText(/^Confirm password/i), {
      target: { value: 'StrongNewPassword123!' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Set local password/i }));

    await waitFor(() => {
      expect(setCalls).toBe(1);
    });
    expect(await screen.findByText(/Local password added/i)).toBeInTheDocument();
  });

  it('TotpMfaSection supports passwordless account starting 2FA via StepUpModal without a password field', async () => {
    setCsrfToken('a.csrf-mfa');
    const userNoPw = makeUser({ role: 'admin', has_password: false, mfa_enabled: false });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(
          JSON.stringify({
            authenticated: true,
            user: userNoPw,
            csrf_token: 'a.csrf-mfa',
            google_oauth_enabled: true,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/mfa/totp/setup' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body));
        expect(body.step_up_token).toBeUndefined();
        return new Response(
          JSON.stringify({
            error: 'step_up_required',
            description: 'Step-up required',
            errors: {
              action: 'totp_setup',
              allowed_methods: ['passkey', 'google_oauth'],
              reason: 'fresh_reauth_required',
            },
          }),
          { status: 403 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/settings/notifications']}>
        <AuthProvider>
          <TotpMfaSection />
        </AuthProvider>
      </MemoryRouter>,
    );

    const startBtn = await screen.findByRole('button', { name: /Set up 2FA/i });
    expect(screen.queryByLabelText(/Current password/i)).not.toBeInTheDocument();
    fireEvent.click(startBtn);

    expect(await screen.findByRole('heading', { name: /Verify your identity/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Re-authenticate with Google/i })).toBeInTheDocument();
  });
});
