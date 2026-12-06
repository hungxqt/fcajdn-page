import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, getCachedCsrfToken, setCsrfToken } from '../../lib/csrf';
import { EmailChangeConfirmPage } from '../../pages/me/EmailChangeConfirmPage';
import type { UserView } from '../../types/api';

function LocationProbe() {
  const loc = useLocation();
  return <div data-testid="loc-probe">{`${loc.pathname}${loc.search}`}</div>;
}

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'old@example.com',
    name: 'Trần Minh',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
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
    pending_email_change: {
      pending_email: 'new@example.com',
      requested_at: '2026-11-17T08:00:00Z',
      expires_at: '2026-11-18T08:00:00Z',
    },
    ...overrides,
  };
}

describe('Finding 8 EmailChangeConfirmPage', () => {
  beforeEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
  });

  it('strips ?token= from URL on mount, requires explicit click, rotates CSRF/session cookie, and shows new email', async () => {
    setCsrfToken('old-csrf');
    const confirmCalls: { url: string; token?: string }[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser()), { status: 200 });
      }
      if (url === '/api/v1/me/email-change/confirm' && init?.method === 'POST') {
        const parsed = JSON.parse(String(init.body || '{}')) as { token?: string };
        confirmCalls.push({ url, token: parsed.token });
        return new Response(
          JSON.stringify({
            csrf_token: 'rotated-csrf',
            user: makeUser({
              email: 'new@example.com',
              pending_email_change: null,
            }),
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/me/email-change?token=secret-change-token']}>
          <Routes>
            <Route
              path="/me/email-change"
              element={
                <>
                  <EmailChangeConfirmPage />
                  <LocationProbe />
                </>
              }
            />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    // Token scrubbed from URL immediately without triggering POST on GET load
    await waitFor(() => {
      expect(screen.getByTestId('loc-probe')).toHaveTextContent('/me/email-change');
      expect(screen.getByTestId('loc-probe').textContent).not.toContain('secret-change-token');
    });
    expect(confirmCalls).toHaveLength(0);

    // User identity and pending target displayed
    expect(await screen.findByText('Trần Minh')).toBeInTheDocument();
    expect(screen.getByText('new@example.com')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Confirm email change' }));

    expect(await screen.findByRole('heading', { name: 'Email changed' })).toBeInTheDocument();
    expect(confirmCalls).toEqual([
      { url: '/api/v1/me/email-change/confirm', token: 'secret-change-token' },
    ]);
    expect(getCachedCsrfToken()).toBe('rotated-csrf');
    expect(window.sessionStorage.getItem('eventhub_access_token')).toBeNull();
    // BUG-09: the account page is /settings/notifications; /me is the My events list.
    expect(screen.getByRole('link', { name: 'Back to account' })).toHaveAttribute(
      'href',
      '/settings/notifications',
    );
  });

  it('shows friendly errors when token is missing or expired', async () => {
    setCsrfToken('old-csrf');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser()), { status: 200 });
      }
      if (url === '/api/v1/me/email-change/confirm') {
        return new Response(
          JSON.stringify({ error: 'token_expired', description: 'Expired' }),
          { status: 400 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { unmount } = render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/me/email-change']}>
          <Routes>
            <Route path="/me/email-change" element={<EmailChangeConfirmPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );
    expect(await screen.findByText(/missing its verification token/i)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Back to account' })).toHaveAttribute('href', '/settings/notifications');
    unmount();

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/me/email-change?token=expired-tok']}>
          <Routes>
            <Route path="/me/email-change" element={<EmailChangeConfirmPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Confirm email change' }));
    expect(await screen.findByText(/Link has expired/i)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Back to account' })).toHaveAttribute('href', '/settings/notifications');
  });
});
