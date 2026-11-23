import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { profileRedirectPath } from '../../lib/profile';
import { clearSession, saveSession } from '../../lib/storage';
import { AccountPage } from '../../pages/me/AccountPage';
import type { UserView } from '../../types/api';

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'lan.nguyen@example.com',
    name: 'Lan Nguyen',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-16T03:00:00Z',
    email_ownership: { status: 'unproven', verified_at: null },
    verification: { status: 'verified', method: 'admin_manual', verified_at: '2026-11-16T04:00:00Z' },
    avatar_version: '0',
    avatar: null,
    ...overrides,
  };
}

const SLOW = { timeout: 15000 };
let patchBody: Record<string, unknown> | null = null;

function mockApi(initial: UserView) {
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input.toString();
    if (url === '/api/v1/me' && init?.method === 'PATCH') {
      patchBody = JSON.parse(String(init.body));
      return new Response(JSON.stringify({ ...initial, profile: patchBody }), { status: 200 });
    }
    if (url === '/api/v1/me') return new Response(JSON.stringify(initial), { status: 200 });
    if (url.startsWith('/api/v1/me/registrations')) return new Response(JSON.stringify({ data: [], page: 1, page_size: 100, total: 0, total_pages: 0 }), { status: 200 });
    if (url === '/api/v1/me/notification-preferences') return new Response(JSON.stringify({ data: [] }), { status: 200 });
    return new Response('{}', { status: 404 });
  });
}

function renderAt(path: string) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <AuthProvider>
        <AccountPage />
      </AuthProvider>
    </MemoryRouter>,
  );
}

vi.setConfig({ testTimeout: 30000 });

describe('applicant profile lives in the account settings page', () => {
  beforeEach(() => {
    patchBody = null;
    clearSession();
    saveSession('jwt-profile', 3600);
  });
  afterEach(() => {
    cleanup();
    clearSession();
    vi.restoreAllMocks();
  });

  it('shows the required fields with Facebook and LinkedIn icons inside Profile details', async () => {
    mockApi(makeUser());
    renderAt('/settings/notifications');
    const linkedin = await screen.findByLabelText(/LinkedIn URL/i, {}, SLOW);
    const facebook = screen.getByLabelText(/Facebook URL/i);
    expect(linkedin).toBeRequired();
    expect(facebook).toBeRequired();
    expect(linkedin.closest('[data-slot="field"]')?.querySelector('svg')).not.toBeNull();
    expect(facebook.closest('[data-slot="field"]')?.querySelector('svg')).not.toBeNull();
    expect(screen.getByLabelText(/Current status/i)).toBeInTheDocument();
    expect(screen.getByLabelText(/Cloud experience/i)).toBeInTheDocument();
    expect(screen.getByLabelText(/Full name/i)).toBeInTheDocument();
  });

  it('rejects non-https links and saves a complete profile from the same page', async () => {
    mockApi(makeUser());
    renderAt('/settings/notifications');
    fireEvent.change(await screen.findByLabelText(/Current status/i, {}, SLOW), { target: { value: 'student' } });
    fireEvent.change(await screen.findByLabelText(/^School/i), { target: { value: 'Danang University' } });
    fireEvent.change(screen.getByLabelText(/Cloud experience/i), { target: { value: 'lt_1' } });
    fireEvent.change(screen.getByLabelText(/LinkedIn URL/i), { target: { value: 'http://linkedin.com/in/lan' } });
    fireEvent.change(screen.getByLabelText(/Facebook URL/i), { target: { value: 'https://www.facebook.com/lan' } });
    fireEvent.click(screen.getByRole('button', { name: /save applicant profile/i }));
    expect(await screen.findByText(/valid HTTPS link/i)).toBeInTheDocument();
    expect(patchBody).toBeNull();

    fireEvent.change(screen.getByLabelText(/LinkedIn URL/i), { target: { value: 'https://www.linkedin.com/in/lan' } });
    fireEvent.click(screen.getByRole('button', { name: /save applicant profile/i }));
    await waitFor(() => expect(patchBody).not.toBeNull());
    expect(patchBody).toMatchObject({
      occupation_status: 'student',
      school_name: 'Danang University',
      cloud_experience_band: 'lt_1',
      linkedin_url: 'https://www.linkedin.com/in/lan',
      facebook_url: 'https://www.facebook.com/lan',
    });
    expect(await screen.findByText(/Profile saved/i)).toBeInTheDocument();
  });

  it('shows the incomplete-profile notice and sends applicants to the account page', async () => {
    expect(profileRedirectPath('/events/e1')).toBe('/settings/notifications?incomplete=1&next=%2Fevents%2Fe1#profile-details');
    mockApi(makeUser());
    renderAt('/settings/notifications?incomplete=1&next=%2Fevents%2Fe1');
    expect(await screen.findByLabelText(/LinkedIn URL/i, {}, SLOW)).toBeInTheDocument();
    expect(screen.getByText(/Complete the required fields before applying/i)).toBeInTheDocument();
  });
});
