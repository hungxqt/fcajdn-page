import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { ApplyToSpeakPage } from '../../pages/me/ApplyToSpeakPage';
import { clearSession, saveSession } from '../../lib/storage';

const futureIso = (hoursOffset: number) => new Date(Date.now() + hoursOffset * 3600 * 1000).toISOString();

const { mockUseAuth } = vi.hoisted(() => ({ mockUseAuth: vi.fn() }));

vi.mock('../../context/AuthContext', () => ({
  useAuth: mockUseAuth,
  useOptionalAuth: mockUseAuth,
}));

const USER = { id: 'u-user', name: 'Nguyen Van A', email: 'a@example.com', role: 'user' };
const REASON = 'I want to learn more about Rust and async runtimes.';

function SettingsEcho() {
  const loc = useLocation();
  return <div data-testid="settings-echo">{`${loc.pathname}${loc.search}${loc.hash}`}</div>;
}

function buildEvent() {
  return {
    id: 'ev-1',
    title: 'Rust & React Workshop',
    description: 'Details',
    status: 'published',
    starts_at: futureIso(48),
    ends_at: futureIso(52),
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'online', online_url: null },
    capacity: 50,
    registered_count: 10,
    seats_remaining: 40,
    registration_closes_at: futureIso(47),
    registration_window: { is_open: true, closes_at: futureIso(47) },
    max_speakers: 5,
    approved_speaker_count: 1,
    speaker_application_window: { enabled: true, is_open: true, closes_at: futureIso(24) },
    viewer: { can_manage: false, participation: null, can_register_as_attendee: true },
  };
}

function profileIncompleteResponse() {
  return new Response(
    JSON.stringify({
      error: 'profile_incomplete',
      description: 'Complete your applicant profile.',
      errors: { missing_fields: ['occupation_status', 'cloud_experience_band', 'linkedin_url'] },
    }),
    { status: 409 },
  );
}

function mockApi(postPath: string, onPost: () => void) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = typeof input === 'string' ? input : input.toString();
    const method = init?.method ?? 'GET';
    if (method === 'POST' && url === postPath) {
      onPost();
      return profileIncompleteResponse();
    }
    if (url.startsWith('/api/v1/events/ev-1/program')) {
      return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }), { status: 200 });
    }
    if (url.startsWith('/api/v1/me/registrations')) {
      return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 1, total_pages: 1, total_items: 0 } }), { status: 200 });
    }
    if (url === '/api/v1/events/ev-1') return new Response(JSON.stringify(buildEvent()), { status: 200 });
    return new Response('{}', { status: 404 });
  });
}

describe('profile_incomplete handling', () => {
  beforeEach(() => {
    saveSession('test-access', 3600);
    localStorage.clear();
    mockUseAuth.mockReturnValue({ user: USER, loading: false, isAdmin: false });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    clearSession();
  });

  it('registration modal asks only for the reason and shows who is registering', async () => {
    mockApi('/api/v1/events/ev-1/registrations', () => undefined);
    render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <Routes><Route path="/events/:eventId" element={<EventDetailPage />} /></Routes>
      </MemoryRouter>,
    );
    fireEvent.click((await screen.findAllByRole('button', { name: 'Register to attend' }))[0]);
    await screen.findByLabelText(/Reason for attending/i);
    expect(screen.getAllByRole('textbox')).toHaveLength(1);
    expect(screen.queryByLabelText('Full name')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('Email')).not.toBeInTheDocument();
    expect(screen.getByText('Registering as Nguyen Van A (a@example.com)')).toBeInTheDocument();
  });

  it('keeps the user in the registration modal, lists missing items, and navigates only on button click', async () => {
    const posts = vi.fn();
    mockApi('/api/v1/events/ev-1/registrations', posts);
    render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <Routes>
          <Route path="/events/:eventId" element={<EventDetailPage />} />
          <Route path="/settings/notifications" element={<SettingsEcho />} />
        </Routes>
      </MemoryRouter>,
    );
    fireEvent.click((await screen.findAllByRole('button', { name: 'Register to attend' }))[0]);
    fireEvent.change(await screen.findByLabelText(/Reason for attending/i), { target: { value: REASON } });
    fireEvent.click(screen.getByRole('button', { name: 'Submit registration' }));

    expect(await screen.findByText(/applicant profile must be completed before registering/i)).toBeInTheDocument();
    for (const label of ['Current status', 'Cloud experience', 'LinkedIn link']) {
      expect(screen.getByText(label)).toBeInTheDocument();
    }
    expect(screen.queryByText('Facebook link')).not.toBeInTheDocument();
    expect(posts).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('settings-echo')).not.toBeInTheDocument();
    expect(screen.getByLabelText(/Reason for attending/i)).toHaveValue(REASON);

    fireEvent.click(screen.getByRole('button', { name: 'Update application profile' }));
    const echo = await screen.findByTestId('settings-echo');
    expect(echo).toHaveTextContent(`/settings/notifications?incomplete=1&next=${encodeURIComponent('/events/ev-1')}#profile-details`);
  });

  it('keeps the speaker apply page in place with a notice and navigates only on button click', async () => {
    const posts = vi.fn();
    mockApi('/api/v1/events/ev-1/speaker-submissions', posts);
    render(
      <MemoryRouter initialEntries={['/events/ev-1/apply']}>
        <Routes>
          <Route path="/events/:eventId/apply" element={<ApplyToSpeakPage />} />
          <Route path="/settings/notifications" element={<SettingsEcho />} />
        </Routes>
      </MemoryRouter>,
    );
    fireEvent.change(await screen.findByLabelText(/Topic title/i), { target: { value: 'Async Rust internals' } });
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Continue' }));
    fireEvent.click(await screen.findByLabelText(/I confirm that this information is accurate/i));
    fireEvent.click(screen.getByRole('button', { name: 'Submit a talk' }));

    expect(await screen.findByText(/applicant profile must be completed before submitting a talk/i)).toBeInTheDocument();
    expect(screen.getByText('Current status')).toBeInTheDocument();
    expect(screen.getByText('Cloud experience')).toBeInTheDocument();
    expect(screen.getByText('LinkedIn link')).toBeInTheDocument();
    expect(posts).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('settings-echo')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Update application profile' }));
    const echo = await screen.findByTestId('settings-echo');
    await waitFor(() => expect(echo).toHaveTextContent(`next=${encodeURIComponent('/events/ev-1/apply')}#profile-details`));
  });
});
