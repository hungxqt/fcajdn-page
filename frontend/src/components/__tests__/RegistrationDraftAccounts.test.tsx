import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider, useAuth } from '../../context/AuthContext';
import { clearCsrfToken } from '../../lib/csrf';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import type { UserView } from '../../types/api';

const futureIso = (hours: number) => new Date(Date.now() + hours * 3_600_000).toISOString();

function makeUser(id: string, email: string): UserView {
  return {
    id, email, name: id, role: 'user', status: 'active', email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
    pending_email_change: null, avatar_version: '0', avatar: null, mfa_enabled: false, mfa_enabled_at: null, has_password: true,
    headline: null, default_speaker_bio: null, github_url: null, linkedin_url: null, website_url: null,
    technical_interests: [],
    personalization_enabled: true,
    profile: {
      occupation_status: 'student', school_name: 'S', cloud_experience_band: 'lt_1', job_title: null, company_name: null,
      linkedin_url: 'https://www.linkedin.com/in/x', facebook_url: 'https://www.facebook.com/x', complete: true, missing_fields: [],
    },
  };
}

const EVENT = {
  id: 'ev-1', title: 'Shared Event', description: 'd', status: 'published',
  starts_at: futureIso(48), ends_at: futureIso(52), timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'online', venue_name: null, venue_address: null, online_url: null },
  capacity: 50, registered_count: 1, seats_remaining: 49, registration_opens_at: null,
  registration_closes_at: futureIso(47), registration_window: { opens_at: null, closes_at: futureIso(47), is_open: true },
  speaker_application_window: { enabled: false, closes_at: null, is_open: false },
  max_speakers: null, approved_speaker_count: 0, banner_version: '0', banner: null, intake_questions: [],
  viewer: { can_manage: false, participation: null, attendee_participation: null, speaker_participation: null, co_speaker_participation: null, staff_role: null },
};

function Controls() {
  const { login, logout, user } = useAuth();
  return (
    <div>
      <span data-testid="who">{user?.id ?? 'guest'}</span>
      <button type="button" onClick={() => void login('b@example.com', 'Password123!')}>LoginB</button>
      <button type="button" onClick={() => void logout()}>Logout</button>
    </div>
  );
}

beforeEach(() => {
  clearCsrfToken();
  localStorage.clear();
  sessionStorage.clear();
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  clearCsrfToken();
});

describe('round 2 · registration draft between accounts', () => {
  it('A types a draft and signs out; B signs in on the same tab and does not see it', async () => {
    let signedIn: UserView | null = makeUser('user-a', 'a@example.com');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/auth/bootstrap') {
        return new Response(JSON.stringify({ authenticated: Boolean(signedIn), user: signedIn, csrf_token: 'p.boot' }), { status: 200 });
      }
      if (url === '/api/v1/auth/logout') { signedIn = null; return new Response(null, { status: 204 }); }
      if (url === '/api/v1/auth/csrf') return new Response(JSON.stringify({ csrf_token: 'p.csrf' }), { status: 200 });
      if (url === '/api/v1/auth/login' && method === 'POST') {
        signedIn = makeUser('user-b', 'b@example.com');
        return new Response(JSON.stringify({ csrf_token: 'a.b', user: signedIn }), { status: 200 });
      }
      if (url === '/api/v1/events/ev-1') return new Response(JSON.stringify(EVENT), { status: 200 });
      if (url.startsWith('/api/v1/events/ev-1/program')) {
        return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } }), { status: 200 });
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 1, total_items: 0, total_pages: 1 } }), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <AuthProvider>
          <Controls />
          <Routes><Route path="/events/:eventId" element={<EventDetailPage />} /></Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('user-a'));
    fireEvent.click((await screen.findAllByRole('button', { name: 'Register to attend' }))[0]);
    fireEvent.change(await screen.findByLabelText(/Reason for attending/i), { target: { value: 'A private reason for attending' } });
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

    fireEvent.click(screen.getByRole('button', { name: 'Logout' }));
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('guest'));
    expect(Object.keys(sessionStorage).filter((k) => k.includes('registration-draft'))).toEqual([]);

    fireEvent.click(screen.getByRole('button', { name: 'LoginB' }));
    await waitFor(() => expect(screen.getByTestId('who')).toHaveTextContent('user-b'));
    fireEvent.click((await screen.findAllByRole('button', { name: 'Register to attend' }))[0]);
    expect(await screen.findByLabelText(/Reason for attending/i)).toHaveValue('');
  });
});
