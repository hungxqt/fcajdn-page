import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { ApplyToSpeakPage } from '../../pages/me/ApplyToSpeakPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';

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

function renderEventPage(initial = '/events/ev-1') {
  return render(
    <MemoryRouter initialEntries={[initial]}>
      <Routes>
        <Route path="/events/:eventId" element={<EventDetailPage />} />
        <Route path="/login" element={<SettingsEcho />} />
        <Route path="/me/events/:eventId" element={<SettingsEcho />} />
        <Route path="/me/profile" element={<SettingsEcho />} />
      </Routes>
    </MemoryRouter>,
  );
}

function stickyBar() {
  return document.querySelector('[data-slot="sticky-register-bar"]') as HTMLElement;
}

function mockEvent(event: Record<string, unknown>) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = typeof input === 'string' ? input : input.toString();
    if (url.startsWith('/api/v1/events/ev-1/program')) {
      return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }), { status: 200 });
    }
    if (url.startsWith('/api/v1/me/registrations')) {
      return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 1, total_pages: 1, total_items: 0 } }), { status: 200 });
    }
    if (url === '/api/v1/events/ev-1') return new Response(JSON.stringify(event), { status: 200 });
    return new Response('{}', { status: 404 });
  });
}

function attendee(status: string, checkedIn = false) {
  return { type: 'attendee', status, effective_status: status, participation_id: 'p-1', registration_id: 'reg-1', submission_id: null, checked_in: checkedIn };
}

describe('mobile action bar and guest sign-in', () => {
  let intersect: (visible: boolean) => void;
  beforeEach(() => {
    vi.stubGlobal('IntersectionObserver', class {
      constructor(private callback: IntersectionObserverCallback) {}
      observe(target: Element) {
        intersect = (isIntersecting) => this.callback(
          [{ target, isIntersecting } as IntersectionObserverEntry],
          this as unknown as IntersectionObserver,
        );
        intersect(false);
      }
      disconnect() {}
    });
    setCsrfToken('csrf-test');
    localStorage.clear();
    sessionStorage.clear();
  });
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('BUG-01: sends a guest from the bottom Register button to /login with next', async () => {
    mockUseAuth.mockReturnValue({ user: null, loading: false, isAdmin: false });
    mockEvent(buildEvent());
    renderEventPage('/events/ev-1?tab=x');
    await screen.findByRole('heading', { level: 1 });
    act(() => intersect(true));
    expect(screen.getAllByRole('link', { name: 'Apply to attend' })).toHaveLength(1);
    act(() => intersect(false));
    const bar = within(stickyBar());
    const link = bar.getByRole('link', { name: 'Apply to attend' });
    expect(link).toHaveAttribute('href', '/login?next=%2Fevents%2Fev-1%3Ftab%3Dx');
    fireEvent.click(link);
    expect(await screen.findByTestId('settings-echo')).toHaveTextContent('/login?next=%2Fevents%2Fev-1%3Ftab%3Dx');
  });

  it('UX-01: a registered attendee gets View ticket, no speaker proposal button', async () => {
    mockUseAuth.mockReturnValue({ user: USER, loading: false, isAdmin: false });
    mockEvent({ ...buildEvent(), viewer: { can_manage: false, participation: null, attendee_participation: attendee('registered') } });
    renderEventPage();
    await screen.findByRole('heading', { level: 1 });
    const bar = within(stickyBar());
    expect(bar.getByRole('link', { name: 'View ticket' })).toHaveAttribute('href', '/me/events/ev-1#ticket');
    expect(bar.queryByRole('link', { name: /speaker proposal/i })).toBeNull();
    expect(screen.getByRole('button', { name: 'Cancel registration' })).toBeInTheDocument();
  });

  it('UX-01: hides Cancel registration once the event has started', async () => {
    mockUseAuth.mockReturnValue({ user: USER, loading: false, isAdmin: false });
    mockEvent({ ...buildEvent(), starts_at: futureIso(-1), viewer: { can_manage: false, participation: null, attendee_participation: attendee('registered') } });
    renderEventPage();
    await screen.findByRole('heading', { level: 1 });
    expect(screen.queryByRole('button', { name: 'Cancel registration' })).toBeNull();
    expect(within(stickyBar()).getByRole('link', { name: 'View ticket' })).toBeInTheDocument();
  });

  it('round 2: hides Cancel registration when starts_at passes while the tab stays open', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    try {
      mockUseAuth.mockReturnValue({ user: USER, loading: false, isAdmin: false });
      const startsAt = new Date(Date.now() + 5 * 60_000).toISOString();
      mockEvent({ ...buildEvent(), starts_at: startsAt, viewer: { can_manage: false, participation: null, attendee_participation: attendee('registered') } });
      renderEventPage();
      expect(await screen.findByRole('button', { name: 'Cancel registration' })).toBeInTheDocument();
      await act(async () => { await vi.advanceTimersByTimeAsync(4 * 60_000); });
      expect(screen.getByRole('button', { name: 'Cancel registration' })).toBeInTheDocument();
      await act(async () => { await vi.advanceTimersByTimeAsync(61_000); });
      expect(screen.queryByRole('button', { name: 'Cancel registration' })).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it('round 2: re-checks the clock when the tab becomes visible again', async () => {
    mockUseAuth.mockReturnValue({ user: USER, loading: false, isAdmin: false });
    const startsAt = Date.now() + 60 * 60_000;
    mockEvent({ ...buildEvent(), starts_at: new Date(startsAt).toISOString(), viewer: { can_manage: false, participation: null, attendee_participation: attendee('registered') } });
    renderEventPage();
    expect(await screen.findByRole('button', { name: 'Cancel registration' })).toBeInTheDocument();
    // A sleeping device skips timers; the wall clock jumps past starts_at and the tab is shown again.
    const dateNow = vi.spyOn(Date, 'now').mockReturnValue(startsAt + 1_000);
    act(() => { document.dispatchEvent(new Event('visibilitychange')); });
    expect(screen.queryByRole('button', { name: 'Cancel registration' })).toBeNull();
    dateNow.mockRestore();
  });

  it('BUG-03: hides Cancel registration after check-in', async () => {
    mockUseAuth.mockReturnValue({ user: USER, loading: false, isAdmin: false });
    mockEvent({ ...buildEvent(), viewer: { can_manage: false, participation: null, attendee_participation: attendee('registered', true) } });
    renderEventPage();
    await screen.findByRole('heading', { level: 1 });
    expect(screen.queryByRole('button', { name: 'Cancel registration' })).toBeNull();
    expect(stickyBar()).toHaveTextContent('Checked in');
  });

  it('offers a profile update when an older response has no field list', async () => {
    mockUseAuth.mockReturnValue({ user: { ...USER, profile: { complete: false, missing_fields: [] } }, loading: false, isAdmin: false });
    mockEvent(buildEvent());
    renderEventPage();
    fireEvent.click((await screen.findAllByRole('button', { name: 'Apply to attend' }))[0]);
    expect(await screen.findByRole('button', { name: 'Update application profile' })).toBeInTheDocument();
  });

  it('3.1 · 3: shows missing profile items when the form opens and restores the draft after the profile detour', async () => {
    const incompleteUser = { ...USER, profile: { complete: false, missing_fields: ['occupation_status', 'linkedin_url', 'facebook_url'] } };
    mockUseAuth.mockReturnValue({ user: incompleteUser, loading: false, isAdmin: false });
    mockEvent(buildEvent());
    const view = renderEventPage();
    fireEvent.click((await screen.findAllByRole('button', { name: 'Apply to attend' }))[0]);
    expect(await screen.findByText(/Add or fix the required information in your applicant profile before registering/i)).toBeInTheDocument();
    expect(screen.getByText('LinkedIn link')).toBeInTheDocument();
    expect(screen.getByText('Facebook link')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/Reason for attending/i), { target: { value: REASON } });
    fireEvent.click(screen.getByRole('button', { name: 'Update application profile' }));
    expect(await screen.findByTestId('settings-echo')).toHaveTextContent('next=%2Fevents%2Fev-1%3Fapply%3D1');
    view.unmount();

    // Back from the profile page: the form reopens with the typed reason.
    mockUseAuth.mockReturnValue({ user: { ...USER, profile: { complete: true, missing_fields: [] } }, loading: false, isAdmin: false });
    renderEventPage('/events/ev-1?apply=1');
    expect(await screen.findByLabelText(/Reason for attending/i)).toHaveValue(REASON);
    expect(screen.queryByText(/Add or fix the required information in your applicant profile/i)).toBeNull();
  });
});

describe('profile_incomplete handling', () => {
  beforeEach(() => {
    setCsrfToken('csrf-test');
    localStorage.clear();
    mockUseAuth.mockReturnValue({ user: USER, loading: false, isAdmin: false });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('registration modal asks only for the reason and shows who is registering', async () => {
    mockApi('/api/v1/events/ev-1/registrations', () => undefined);
    render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <Routes><Route path="/events/:eventId" element={<EventDetailPage />} /></Routes>
      </MemoryRouter>,
    );
    fireEvent.click((await screen.findAllByRole('button', { name: 'Apply to attend' }))[0]);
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
          <Route path="/me/profile" element={<SettingsEcho />} />
        </Routes>
      </MemoryRouter>,
    );
    fireEvent.click((await screen.findAllByRole('button', { name: 'Apply to attend' }))[0]);
    fireEvent.change(await screen.findByLabelText(/Reason for attending/i), { target: { value: REASON } });
    fireEvent.click(screen.getByRole('button', { name: 'Submit registration' }));

    expect(await screen.findByText(/Add or fix the required information in your applicant profile before registering/i)).toBeInTheDocument();
    for (const label of ['Current status', 'Cloud experience', 'LinkedIn link']) {
      expect(screen.getByText(label)).toBeInTheDocument();
    }
    expect(screen.queryByText('Facebook link')).not.toBeInTheDocument();
    expect(posts).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('settings-echo')).not.toBeInTheDocument();
    expect(screen.getByLabelText(/Reason for attending/i)).toHaveValue(REASON);

    fireEvent.click(screen.getByRole('button', { name: 'Update application profile' }));
    const echo = await screen.findByTestId('settings-echo');
    // `apply=1` reopens the form with the saved draft when the profile page sends the user back (3.1 · 3).
    expect(echo).toHaveTextContent(`/me/profile?incomplete=1&next=${encodeURIComponent('/events/ev-1?apply=1')}#applicant-profile`);
  });

  it('keeps the speaker apply page in place with a notice and navigates only on button click', async () => {
    const posts = vi.fn();
    mockApi('/api/v1/events/ev-1/speaker-submissions', posts);
    render(
      <MemoryRouter initialEntries={['/events/ev-1/apply']}>
        <Routes>
          <Route path="/events/:eventId/apply" element={<ApplyToSpeakPage />} />
          <Route path="/me/profile" element={<SettingsEcho />} />
        </Routes>
      </MemoryRouter>,
    );
    fireEvent.change(await screen.findByLabelText(/Topic title/i), { target: { value: 'Async Rust internals' } });
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Continue' }));
    fireEvent.click(await screen.findByLabelText(/I confirm that this information is accurate/i));
    fireEvent.click(screen.getByRole('button', { name: 'Submit a talk' }));

    expect(await screen.findByText(/Add or fix the required information in your applicant profile before submitting a talk/i)).toBeInTheDocument();
    expect(screen.getByText('Current status')).toBeInTheDocument();
    expect(screen.getByText('Cloud experience')).toBeInTheDocument();
    expect(screen.getByText('LinkedIn link')).toBeInTheDocument();
    expect(posts).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('settings-echo')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Update application profile' }));
    const echo = await screen.findByTestId('settings-echo');
    await waitFor(() => expect(echo).toHaveTextContent(`next=${encodeURIComponent('/events/ev-1/apply')}#applicant-profile`));
  });
});
