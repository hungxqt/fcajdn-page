import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AuthProvider } from '@/context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '@/lib/csrf';
import type { UserView } from '@/types/api';
import { ProfileSettings } from './ProfileSettings';

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'member@example.com',
    name: 'Lan Nguyen',
    role: 'user',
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
      occupation_status: 'student',
      school_name: 'DUT',
      cloud_experience_band: 'lt_1',
      job_title: null,
      company_name: null,
      linkedin_url: null,
      facebook_url: null,
      complete: true,
      missing_fields: [],
    },
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
  clearCsrfToken();
  vi.restoreAllMocks();
});

describe('ProfileSettings personalization opt-out toggle', () => {
  it('toggles personalization_enabled via PATCH /api/v1/me and updates accessible state', async () => {
    setCsrfToken('csrf-test-token');
    let current = makeUser({ personalization_enabled: true });

    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = (init?.method ?? 'GET').toUpperCase();
      if (url === '/api/v1/me' && method === 'GET') {
        return new Response(JSON.stringify(current), { status: 200 });
      }
      if (url === '/api/v1/me' && method === 'PATCH') {
        const patch = JSON.parse(String(init?.body ?? '{}')) as { personalization_enabled?: boolean };
        current = makeUser({
          personalization_enabled: patch.personalization_enabled ?? current.personalization_enabled,
        });
        return new Response(JSON.stringify(current), { status: 200 });
      }
      if (url.includes('/api/v1/tags/suggestions')) {
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      }
      return new Response(JSON.stringify({}), { status: 200 });
    });

    render(
      <MemoryRouter>
        <AuthProvider>
          <ProfileSettings />
        </AuthProvider>
      </MemoryRouter>,
    );

    const toggle = await screen.findByRole('button', { name: 'Recommendations: On' });
    expect(toggle).toHaveAttribute('aria-pressed', 'true');

    fireEvent.click(toggle);

    expect(
      await screen.findByRole('button', { name: 'Recommendations: Off' }),
    ).toHaveAttribute('aria-pressed', 'false');
    expect(
      screen.getByText(/Personalized event recommendations turned off/i),
    ).toBeInTheDocument();

    await waitFor(() => {
      const patchCall = fetchMock.mock.calls.find(
        ([u, i]) => u === '/api/v1/me' && (i?.method ?? 'GET').toUpperCase() === 'PATCH',
      );
      expect(patchCall).toBeDefined();
      expect(JSON.parse(String(patchCall?.[1]?.body))).toEqual({ personalization_enabled: false });
    });
  });
});
