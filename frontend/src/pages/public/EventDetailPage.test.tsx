import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { Link, MemoryRouter, Route, Routes } from 'react-router-dom';
import { APPLICATION_REVIEW_NOTICE } from '../../components/events/attendeeApplicationCopy';
import { AuthProvider } from '../../context/AuthContext';
import * as calendarIcs from '../../lib/calendarIcs';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { EventView, UserView } from '../../types/api';
import { EventDetailPage } from './EventDetailPage';

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'attendee@example.com',
    name: 'Nguyễn An',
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

function makeEvent(overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-1',
    title: 'Rust Summit Hanoi',
    description: '# Tổng quan\nNội dung **Markdown** và <script>alert(1)</script>',
    selection_criteria_note: null,
    status: 'published',
    starts_at: '2026-12-20T02:00:00Z',
    ends_at: '2026-12-20T09:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'hybrid',
      venue_name: 'Hội trường A',
      venue_address: 'Hà Nội',
      online_url: 'https://meet.example.com/rust-hanoi',
    },
    capacity: 50,
    registered_count: 10,
    seats_remaining: 40,
    registration_opens_at: null,
    registration_closes_at: '2026-12-19T16:59:00Z',
    registration_window: {
      opens_at: null,
      closes_at: '2026-12-19T16:59:00Z',
      is_open: true,
    },
    speaker_application_window: {
      enabled: true,
      closes_at: '2026-12-10T16:59:00Z',
      is_open: true,
    },
    speaker_materials_closes_at: null,
    max_speakers: 5,
    approved_speaker_count: 1,
    banner_version: '1',
    banner: {
      id: 'ban-1',
      url: '/api/v1/events/ev-1/banner/ban-1',
      content_type: 'image/webp',
      width: 1280,
      height: 720,
      size_bytes: 98_000,
      updated_at: '2026-11-17T08:00:00Z',
    },
    published_at: '2026-11-05T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    recap_markdown: null,
    recording_url: null,
    series: null,
    topic_tags: [],
    qa_enabled: true,
    qa_require_check_in: false,
    networking_directory_enabled: true,
    live_engagement_enabled: true,
    intake_questions: [],
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-17T08:00:00Z',
    viewer: {
      participation: null,
      attendee_participation: null,
      speaker_participation: null,
      co_speaker_participation: null,
      self_service_restricted: false,
      restriction: null,
      can_manage: false,
      staff_role: null,
    },
    ...overrides,
  };
}

function viewerWithAttendee(registrationId: string, status: 'pending' | 'registered' | 'rejected'): EventView['viewer'] {
  return {
    ...makeEvent().viewer!,
    attendee_participation: {
      type: 'attendee',
      status,
      effective_status: status,
      registration_id: registrationId,
      participation_id: 'part-1',
      checked_in: false,
      submission_id: null,
      reconfirmation_status: 'not_requested',
      reconfirmation_requested_at: null,
      reconfirmation_responded_at: null,
      reconfirmation_open_at: null,
      reconfirmation_auto_release_deadline_at: null,
      can_reconfirm: false,
    },
  };
}

async function submitAndRefreshApplication(initialEvent: EventView, refreshedEvent: EventView, failFirstRefresh = false, expectSticky = true) {
  setCsrfToken('csrf-user');
  let posts = 0;
  let refreshes = 0;
  const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = String(input);
    if (url === '/api/v1/auth/bootstrap') return new Response('{}', { status: 404 });
    if (url === '/api/v1/me') return Response.json(makeUser());
    if (url === '/api/v1/events/ev-1/registrations' && init?.method === 'POST') {
      posts += 1;
      return Response.json({
        id: 'reg-new', status: 'pending', effective_status: 'pending', event: initialEvent,
      }, { status: 201 });
    }
    if (url === '/api/v1/events/ev-1') {
      if (posts === 0) return Response.json(initialEvent);
      refreshes += 1;
      if (failFirstRefresh && refreshes === 1) return new Response('{}', { status: 500 });
      return Response.json(failFirstRefresh && refreshes === 2 ? initialEvent : refreshedEvent);
    }
    return Response.json({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
  });

  render(
    <AuthProvider>
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <Routes><Route path="/events/:eventId" element={<EventDetailPage />} /></Routes>
      </MemoryRouter>
    </AuthProvider>,
  );

  const heading = await screen.findByRole('heading', { name: 'Event registration' });
  const aside = within(heading.closest('aside')!);
  fireEvent.click(await aside.findByRole('button', { name: initialEvent.viewer?.attendee_participation ? 'Apply again' : 'Apply to attend' }));
  fireEvent.change(await screen.findByLabelText(/Reason for attending/i), { target: { value: 'I want to learn more about Rust and async runtimes.' } });
  fireEvent.click(screen.getByRole('button', { name: 'Submit registration' }));
  const confirmation = await screen.findByRole('region', { name: 'Application submitted' });
  const bar = expectSticky ? within(await screen.findByRole('region', { name: 'Participation actions' })) : aside;
  return { aside, bar, confirmation, fetchMock, postCount: () => posts };
}

function renderAttendeeEvent() {
  const startsAt = Date.now() + 86_400_000;
  const event = makeEvent({
    starts_at: new Date(startsAt).toISOString(),
    ends_at: new Date(startsAt + 3_600_000).toISOString(),
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
  });
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = String(input);
    if (url === '/api/v1/auth/bootstrap') return new Response('{}', { status: 404 });
    if (url === '/api/v1/me') return Response.json(makeUser());
    if (url === '/api/v1/events/ev-1') return Response.json(event);
    return Response.json({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
  });
  return render(
    <AuthProvider>
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <Routes><Route path="/events/:eventId" element={<EventDetailPage />} /></Routes>
      </MemoryRouter>
    </AuthProvider>,
  );
}

// The fixtures use fixed December 2026 dates: freeze Date before their deadlines (2026-12-19).
const FIXTURE_NOW = new Date('2026-12-15T00:00:00Z');

describe('EventDetailPage characterization suite', () => {
  beforeEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    clearCsrfToken();
  });

  it('shows the sticky apply action only offscreen and restores keyboard focus to the inline action', async () => {
    const observe = vi.fn();
    const disconnect = vi.fn();
    let emit: (isIntersecting: boolean) => void = () => { throw new Error('Observer did not start'); };
    vi.stubGlobal('IntersectionObserver', class {
      observe = observe;
      disconnect = disconnect;
      constructor(callback: IntersectionObserverCallback) {
        emit = (isIntersecting) => callback([{ isIntersecting } as IntersectionObserverEntry], this as unknown as IntersectionObserver);
      }
    });
    const view = renderAttendeeEvent();
    const inline = await screen.findByRole('button', { name: 'Apply to attend' });
    await waitFor(() => expect(observe).toHaveBeenCalledWith(inline));
    act(() => emit(true));
    expect(screen.getAllByRole('button', { name: 'Apply to attend' })).toEqual([inline]);

    act(() => emit(false));
    const bar = screen.getByRole('region', { name: 'Participation actions' });
    expect(within(bar).getByText(APPLICATION_REVIEW_NOTICE)).toBeVisible();
    const sticky = within(bar).getByRole('button', { name: 'Apply to attend' });
    sticky.focus();
    fireEvent.click(sticky);
    const dialog = await screen.findByRole('dialog', { name: 'Register for event' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(sticky).toHaveFocus());

    act(() => emit(true));
    expect(screen.queryByRole('region', { name: 'Participation actions' })).not.toBeInTheDocument();
    expect(inline).toHaveFocus();
    fireEvent.click(inline);
    expect(await screen.findByRole('dialog', { name: 'Register for event' })).toBeVisible();
    view.unmount();
    expect(disconnect).toHaveBeenCalled();
  });

  it('keeps the inline apply action available without IntersectionObserver', async () => {
    vi.stubGlobal('IntersectionObserver', undefined);
    renderAttendeeEvent();
    const inline = await screen.findByRole('button', { name: 'Apply to attend' });
    expect(screen.queryByRole('region', { name: 'Participation actions' })).not.toBeInTheDocument();
    fireEvent.click(inline);
    expect(await screen.findByRole('dialog', { name: 'Register for event' })).toBeVisible();
  });

  it('renders hero banner + SafeMarkdown overview, hides online_url for non-confirmed viewers, switches tabs, and triggers .ics download', async () => {
    vi.setSystemTime(FIXTURE_NOW);
    setCsrfToken('csrf-user');
    const ev = makeEvent();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser()), { status: 200 });
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response(JSON.stringify(ev), { status: 200 });
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 1, total_items: 0, total_pages: 1 } }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/events/ev-1/program')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                submission_id: 'sub-1',
                topic_title: 'Async Rust Internals',
                topic_description: 'Trình bày **Tokio** và epoll.',
                tags: ['rust'],
                estimated_duration_minutes: 45,
                session_starts_at: null,
                session_ends_at: null,
                session_room: null,
                speaker: { id: 'spk-1', name: 'Diễn giả A', bio: null },
                shared_slide: null,
              },
            ],
            meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const icsSpy = vi.spyOn(calendarIcs, 'downloadEventIcs').mockResolvedValue();

    const { container } = render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-1']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    expect(await screen.findByRole('heading', { level: 1, name: 'Rust Summit Hanoi' })).toBeInTheDocument();

    // Banner is decorative and lazy-loaded above the event title.
    const bannerImg = container.querySelector('img[src="/api/v1/events/ev-1/banner/ban-1"]');
    expect(bannerImg).toHaveAttribute('loading', 'lazy');
    expect(bannerImg).toHaveAttribute('alt', '');

    // SafeMarkdown renders description and escapes <script>
    expect(screen.getByRole('heading', { level: 3, name: 'Tổng quan' })).toBeInTheDocument();
    expect(container.querySelector('script')).toBeNull();
    expect(screen.getByText(/<script>alert\(1\)<\/script>/)).toBeInTheDocument();

    // online_url hidden because viewer is neither admin nor confirmed attendee/speaker
    expect(screen.queryByRole('link', { name: /Online event link/i })).toBeNull();

    // Download .ics calendar button triggers downloadEventIcs
    fireEvent.click(screen.getByRole('button', { name: /Add to calendar/ }));
    await waitFor(() => {
      expect(icsSpy).toHaveBeenCalledWith('ev-1', expect.any(AbortSignal));
    });

    // Program content is visible in the decision-first detail flow.
    expect(await screen.findByText('Async Rust Internals')).toBeInTheDocument();
    // The public agenda shows time and title only; talk descriptions stay off the list.
    expect(screen.queryByText('Tokio')).not.toBeInTheDocument();
  });

  it.each([false, true])('confirms an application at capacity (event refresh fails: %s)', async (refreshFails) => {
    vi.setSystemTime(FIXTURE_NOW);
    setCsrfToken('csrf-user');
    let currentEvent = makeEvent();
    let failNextEventGet = false;
    let applicationPosts = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = init?.method ?? 'GET';
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser()), { status: 200 });
      }
      if (url === '/api/v1/events/ev-1') {
        if (failNextEventGet) {
          failNextEventGet = false;
          return new Response('{}', { status: 500 });
        }
        return new Response(JSON.stringify(currentEvent), { status: 200 });
      }
      if (url.startsWith('/api/v1/me/registrations') && method === 'GET') {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 1, total_items: 0, total_pages: 1 } }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/events/ev-1/program')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1/registrations' && method === 'POST') {
        applicationPosts += 1;
        failNextEventGet = refreshFails;
        currentEvent = makeEvent({
          capacity: 10,
          registered_count: 10,
          seats_remaining: 0,
          viewer: {
            can_manage: false,
            staff_role: null,
            self_service_restricted: false,
            restriction: null,
            participation: null,
            attendee_participation: {
              type: 'attendee',
              status: 'pending',
              effective_status: 'pending',
              registration_id: 'reg-1',
              submission_id: null,
              participation_id: 'part-1',
              checked_in: false,
              reconfirmation_status: 'not_requested',
              reconfirmation_requested_at: null,
              reconfirmation_responded_at: null,
              reconfirmation_open_at: null,
              reconfirmation_auto_release_deadline_at: null,
              can_reconfirm: false,
            },
            speaker_participation: null,
            co_speaker_participation: null,
          },
        });
        return new Response(
          JSON.stringify({
            id: 'reg-1',
            status: 'pending',
            effective_status: 'pending',
            event: { ...currentEvent, title: 'Rust Summit Hanoi 2026' },
          }),
          { status: 201 },
        );
      }
      if (url === '/api/v1/me/registrations/reg-1/cancel' && method === 'POST') {
        currentEvent = makeEvent({
          viewer: { participation: null, attendee_participation: null, speaker_participation: null, co_speaker_participation: null, self_service_restricted: false, restriction: null, can_manage: false, staff_role: null },
        });
        return new Response(
          JSON.stringify({ id: 'reg-1', status: 'cancelled', registered_at: null }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-1']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    const applyBtn = (await screen.findAllByRole('button', { name: 'Apply to attend' }))[0];
    fireEvent.click(applyBtn);

    const reasonInput = await screen.findByLabelText(/Reason for attending/i);
    expect(reasonInput).toHaveFocus();
    fireEvent.change(reasonInput, {
      target: { value: 'Tôi muốn học hỏi sâu hơn về Rust và async runtime.' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Submit registration' }));

    const confirmation = await screen.findByRole('region', { name: 'Application submitted' });
    expect(within(confirmation).getByText('Rust Summit Hanoi 2026')).toBeInTheDocument();
    expect(confirmation).toHaveTextContent('Pending review');
    expect(confirmation).toHaveTextContent('You don’t have a ticket yet.');
    expect(within(confirmation).getByRole('link', { name: 'View my application' })).toHaveAttribute('href', '/me/events/ev-1');
    await waitFor(() => expect(within(confirmation).getByRole('heading')).toHaveFocus());

    if (refreshFails) {
      const retry = await screen.findByRole('button', { name: 'Retry event details' });
      expect(confirmation).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: 'Reload' })).not.toBeInTheDocument();
      expect(screen.queryByRole('button', { name: 'Apply to attend' })).not.toBeInTheDocument();
      fireEvent.click(retry);
      await waitFor(() => expect(retry).not.toBeInTheDocument());
      expect(confirmation).toBeInTheDocument();
    }
    expect(applicationPosts).toBe(1);
    expect(screen.getByText(/does not reserve a seat or provide a ticket/i)).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Online event link/i })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Withdraw application' }));
    const dialog = await screen.findByRole('dialog', { name: 'Withdraw application' });
    expect(dialog).toHaveTextContent('Withdrawing stops review of your application.');
    expect(dialog).toHaveTextContent('You can apply again while registration is open if you have attempts left.');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Withdraw application' }));
    expect(await screen.findByText('Registration application withdrawn.')).toBeInTheDocument();
    expect(confirmation).not.toBeInTheDocument();
  });
  it('keeps the newly submitted application on both surfaces until refresh returns its ID', async () => {
    vi.setSystemTime(FIXTURE_NOW);
    const result = await submitAndRefreshApplication(
      makeEvent({ viewer: viewerWithAttendee('reg-old', 'rejected') }),
      makeEvent({ viewer: viewerWithAttendee('reg-new', 'pending') }),
      true,
    );
    const { aside, bar, confirmation, postCount } = result;
    await screen.findByText('Could not refresh event details.');

    const expectNewApplication = () => {
      expect(confirmation).toHaveTextContent('Pending review');
      for (const surface of [aside, bar]) {
        expect(surface.getByText('Pending review')).toBeInTheDocument();
        expect(surface.queryByText('Not selected')).not.toBeInTheDocument();
        expect(surface.queryByRole('button', { name: /Apply again|Apply to attend|Withdraw application/ })).not.toBeInTheDocument();
      }
      expect(postCount()).toBe(1);
    };

    expectNewApplication();
    fireEvent.click(screen.getByRole('button', { name: 'Retry event details' }));
    await waitFor(() => expect(screen.queryByText('Could not refresh event details.')).not.toBeInTheDocument());
    expectNewApplication();

    fireEvent.click(screen.getByRole('button', { name: 'Retry event details' }));
    expect(await aside.findByRole('button', { name: 'Withdraw application' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Retry event details' })).not.toBeInTheDocument();
    expect(postCount()).toBe(1);
  });

  it('updates the confirmation when the first refresh returns the new registration approved', async () => {
    vi.setSystemTime(FIXTURE_NOW);
    const { aside, confirmation, postCount } = await submitAndRefreshApplication(
      makeEvent(),
      makeEvent({ viewer: viewerWithAttendee('reg-new', 'registered') }),
      false,
      false,
    );
    expect(await aside.findByRole('link', { name: 'View ticket' })).toHaveAttribute('href', '/me/events/ev-1#ticket');
    expect(confirmation).toHaveTextContent('Registered');
    expect(confirmation).not.toHaveTextContent(/Pending review|don’t have a ticket yet/);
    expect(within(confirmation).getByRole('link', { name: 'View my application' })).toHaveAttribute('href', '/me/events/ev-1');
    expect(postCount()).toBe(1);
  });

  it('expires the confirmation when the tab returns after the event starts', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-19T16:58:00Z'));
    const initial = makeEvent();
    const { aside, bar, confirmation, fetchMock } = await submitAndRefreshApplication(
      initial,
      { ...initial, viewer: viewerWithAttendee('reg-new', 'pending') },
    );
    expect(await aside.findByRole('button', { name: 'Withdraw application' })).toBeInTheDocument();
    expect(confirmation).toHaveTextContent('Pending review');
    const eventGets = () => fetchMock.mock.calls.filter(([url]) => url === '/api/v1/events/ev-1').length;
    const refreshCount = eventGets();

    vi.setSystemTime(Date.parse(initial.starts_at));
    fireEvent(document, new Event('visibilitychange'));

    for (const surface of [aside, bar]) {
      expect(surface.getByText('Application expired')).toBeInTheDocument();
      expect(surface.queryByRole('button', { name: 'Withdraw application' })).not.toBeInTheDocument();
    }
    expect(confirmation).toHaveTextContent('Application expired');
    expect(confirmation).toHaveTextContent('The event started before your application was reviewed.');
    expect(confirmation).not.toHaveTextContent('Pending review');
    expect(within(confirmation).getByRole('link', { name: 'View my application' })).toHaveAttribute('href', '/me/events/ev-1');
    // The expiry comes from the clock at once; with live updates off, the returning tab also
    // re-reads the event so organizer changes made meanwhile show up.
    await waitFor(() => expect(eventGets()).toBe(refreshCount + 1));
    expect(confirmation).toHaveTextContent('Application expired');
  });

  it('omits the mobile bar when both application windows are closed and the viewer has no participation', async () => {
    setCsrfToken('csrf-user');
    const closedAt = new Date(Date.now() - 60 * 60_000).toISOString();
    const event = makeEvent({
      starts_at: new Date(Date.now() + 3 * 24 * 60 * 60_000).toISOString(),
      ends_at: new Date(Date.now() + 3 * 24 * 60 * 60_000 + 4 * 60 * 60_000).toISOString(),
      registration_closes_at: closedAt,
      registration_window: { opens_at: null, closes_at: closedAt, is_open: false },
      speaker_application_window: { enabled: false, closes_at: null, is_open: false },
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/auth/bootstrap') return new Response('{}', { status: 404 });
      if (url === '/api/v1/me') return Response.json(makeUser());
      if (url === '/api/v1/events/ev-1') return Response.json(event);
      return Response.json({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
    });

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-1']}>
          <Routes><Route path="/events/:eventId" element={<EventDetailPage />} /></Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    const aside = within(await screen.findByRole('complementary', { name: 'Event registration' }));
    expect(await aside.findByText(/^Registration closed /)).toBeInTheDocument();
    expect(screen.getByText('Registration closed', { selector: '[data-slot="event-status"]' })).toBeInTheDocument();
    expect(aside.queryByRole('button', { name: /Apply to attend|Apply again/ })).toBeNull();
    expect(aside.queryByRole('link', { name: /speaker proposal/i })).toBeNull();
    expect(screen.queryByRole('region', { name: 'Participation actions' })).not.toBeInTheDocument();
  });

  it.each(['application_expired', 'pending'] as const)('shows an expired application in the mobile bar (API status: %s)', async (effectiveStatus) => {
    // Started a minute ago, before the fixture's fixed end (2026-12-20T09:00Z).
    vi.setSystemTime(FIXTURE_NOW);
    setCsrfToken('csrf-user');
    const initialEvent = makeEvent();
    const event = makeEvent({
      starts_at: new Date(Date.now() - 60_000).toISOString(),
      registration_window: { opens_at: null, closes_at: null, is_open: false },
      speaker_application_window: { enabled: false, closes_at: null, is_open: false },
      viewer: {
        ...initialEvent.viewer!,
        attendee_participation: {
          type: 'attendee',
          status: 'pending',
          effective_status: effectiveStatus,
          registration_id: 'reg-1',
          participation_id: 'part-1',
          checked_in: false,
          submission_id: null,
          reconfirmation_status: 'not_requested',
          reconfirmation_requested_at: null,
          reconfirmation_responded_at: null,
          reconfirmation_open_at: null,
          reconfirmation_auto_release_deadline_at: null,
          can_reconfirm: false,
        },
      },
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/auth/bootstrap') return new Response('{}', { status: 404 });
      if (url === '/api/v1/me') return Response.json(makeUser());
      if (url === '/api/v1/events/ev-1') return Response.json(event);
      return Response.json({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
    });

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-1']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    const bar = within(await screen.findByRole('region', { name: 'Participation actions' }));
    expect(await bar.findByText('Application expired')).toBeInTheDocument();
    expect(bar.getByText('The event started before your application was reviewed.')).toBeInTheDocument();
    expect(bar.queryByRole('button')).not.toBeInTheDocument();
    expect(bar.queryByRole('link', { name: /ticket|apply again/i })).not.toBeInTheDocument();
  });

  it('renders completed events cleanly without stale "Join event", "announced soon", or empty live engagement clutter', async () => {
    const completedEvent = makeEvent({
      status: 'completed',
      starts_at: '2026-11-28T06:00:00Z',
      ends_at: '2026-11-28T10:00:00Z',
      seats_remaining: null,
      registered_count: null,
      registration_window: { opens_at: '2026-11-23T09:50:00Z', closes_at: '2026-11-27T10:00:00Z', is_open: false },
      speaker_application_window: { enabled: false, closes_at: null, is_open: false },
      viewer: null,
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/auth/bootstrap' || url === '/api/v1/me') {
        return new Response('{}', { status: 401 });
      }
      if (url === '/api/v1/events/ev-1') return Response.json(completedEvent);
      if (url.includes('/photos') || url.includes('/venue-map')) {
        return new Response('{}', { status: 404 });
      }
      if (url.includes('/polls') || url.includes('/questions')) {
        return Response.json({ polls: [], data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 }, etag: null, recommended_poll_interval_ms: 20000 });
      }
      return Response.json({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
    });

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-1']}>
          <Routes><Route path="/events/:eventId" element={<EventDetailPage />} /></Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    expect(await screen.findByRole('heading', { name: 'Event details' })).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: 'After this event' })).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: 'Live polls & quizzes (0)' })).toBeNull();
    });
    expect(screen.queryByRole('heading', { name: 'Join event' })).toBeNull();
    expect(screen.queryByText('This event has ended.')).toBeNull();
    expect(screen.queryByText('The speakers will be announced soon.')).toBeNull();
    expect(screen.queryByText('Speakers will be announced soon.')).toBeNull();
    expect(screen.queryByRole('heading', { name: 'Live engagement' })).toBeNull();
    expect(screen.queryByRole('heading', { name: /Live Q&A/ })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Sign in to participate' })).toBeNull();
    // Wayfinding back to the list, no calendar export for a finished event, and no empty agenda.
    expect(screen.getByRole('link', { name: 'Back to all events' })).toHaveAttribute('href', '/events');
    expect(screen.queryByRole('button', { name: /Add to calendar/i })).toBeNull();
    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: 'Agenda' })).toBeNull();
    });
    expect(screen.queryByText('The agenda will be announced soon.')).toBeNull();
  });

  function renderDetail() {
    return render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-1']}>
          <Routes><Route path="/events/:eventId" element={<EventDetailPage />} /></Routes>
        </MemoryRouter>
      </AuthProvider>,
    );
  }

  /** Fetch mock for one viewer; `eventFor` decides the event payload per request. */
  function mockApi({ user, eventFor }: { user: UserView | null; eventFor: () => EventView }) {
    return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/auth/bootstrap') return new Response('{}', { status: 404 });
      if (url === '/api/v1/me') return user ? Response.json(user) : new Response('{}', { status: 401 });
      if (url === '/api/v1/events/ev-1') return Response.json(eventFor());
      return Response.json({ data: [], polls: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
    });
  }

  const inHours = (hours: number) => new Date(Date.now() + hours * 60 * 60_000).toISOString();

  it('shows the registration phase with readable dates, the event capacity and one primary action', async () => {
    mockApi({
      user: null,
      eventFor: () => makeEvent({
        starts_at: '2027-12-11T02:00:00Z',
        ends_at: '2027-12-11T10:00:00Z',
        registration_opens_at: null,
        registration_closes_at: '2027-12-10T10:00:00Z',
        registration_window: { opens_at: null, closes_at: '2027-12-10T10:00:00Z', is_open: true },
        speaker_application_window: { enabled: true, closes_at: '2027-12-05T10:00:00Z', is_open: true },
        location: { type: 'in_person', venue_name: 'Hall A', venue_address: '1 Bach Dang, Da Nang', online_url: null },
        capacity: 120,
        registered_count: null,
        seats_remaining: 75,
        viewer: null,
      }),
    });
    renderDetail();

    const aside = within(await screen.findByRole('complementary', { name: 'Event registration' }));
    expect(screen.getByText('Registration open', { selector: '[data-slot="event-status"]' })).toBeInTheDocument();
    expect(aside.getByText('Saturday, December 11, 2027')).toBeInTheDocument();
    expect(aside.getByText('9:00 AM – 5:00 PM (GMT+7)')).toBeInTheDocument();
    expect(aside.getByText('Registration closes December 10, 2027 at 5:00 PM')).toBeInTheDocument();
    expect(aside.getByText('Hall A')).toBeInTheDocument();
    expect(aside.getByText('1 Bach Dang, Da Nang')).toBeInTheDocument();
    expect(aside.getByRole('link', { name: /View Hall A on map/ })).toHaveAttribute('target', '_blank');
    expect(aside.getByRole('button', { name: 'Copy address' })).toBeInTheDocument();
    // Spots remaining with a bar of the share taken; no capacity, confirmed count or percentage.
    expect(aside.getByText('Spots remaining').nextElementSibling).toHaveTextContent('75');
    expect(aside.getByRole('progressbar', { name: 'Spots taken' })).toHaveAttribute('value', '45');
    expect(aside.queryByText(/Event capacity|Target capacity|Confirmed attendees|%/)).toBeNull();

    // One filled action, the speaker proposal as an outline action, the calendar as a quiet one.
    const register = aside.getByRole('link', { name: 'Apply to attend' });
    expect(register).toHaveAttribute('href', expect.stringContaining('/login'));
    expect(aside.getByRole('link', { name: 'Submit a speaker proposal' })).toHaveAttribute('href', expect.stringContaining('/login'));
    expect(aside.getByRole('button', { name: /Add to calendar/ })).toHaveAttribute('data-slot', 'calendar-action');
    expect(aside.queryByRole('link', { name: 'Sign in to participate' })).toBeNull();

    // Before check-in opens nothing live is on the page, not even an empty state.
    expect(await screen.findByText('The agenda will be announced soon.')).toBeInTheDocument();
    expect(screen.getByText('Speakers will be announced soon.')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: /Live Q&A|Live engagement|Live polls/ })).toBeNull();
    expect(screen.queryByText(/active here now|No live polls/)).toBeNull();
  });

  it('turns on only the live features the organizer enabled once the live window opens', async () => {
    let qaEnabled = true;
    let engagementEnabled = false;
    mockApi({
      user: makeUser(),
      eventFor: () => makeEvent({
        starts_at: inHours(-1),
        ends_at: inHours(2),
        registration_closes_at: inHours(-2),
        registration_window: { opens_at: null, closes_at: inHours(-2), is_open: false },
        speaker_application_window: { enabled: false, closes_at: null, is_open: false },
        qa_enabled: qaEnabled,
        live_engagement_enabled: engagementEnabled,
      }),
    });
    const view = renderDetail();

    expect(await screen.findByText('Live', { selector: '[data-slot="event-status"]' })).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: /Live Q&A/ })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Live engagement' })).toBeNull();
    expect(screen.getByRole('heading', { name: 'Event access' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Add to calendar/ })).toBeNull();
    view.unmount();

    qaEnabled = false;
    engagementEnabled = true;
    renderDetail();
    expect(await screen.findByRole('heading', { name: 'Live engagement' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: /Live Q&A|Event Q&A/ })).toBeNull();
    // Zero counts are not printed on the reactions.
    expect(screen.getByRole('button', { name: 'Applause reaction' })).toBeInTheDocument();
    expect(screen.queryByText(/active here now|people here now/)).toBeNull();
  });

  it('applies a switch turned off elsewhere when the tab returns, without a reload', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2027-01-10T03:00:00Z'));
    let qaEnabled = true;
    mockApi({
      user: makeUser(),
      eventFor: () => makeEvent({
        starts_at: '2027-01-10T02:30:00Z',
        ends_at: '2027-01-10T08:00:00Z',
        registration_closes_at: '2027-01-10T02:00:00Z',
        registration_window: { opens_at: null, closes_at: '2027-01-10T02:00:00Z', is_open: false },
        speaker_application_window: { enabled: false, closes_at: null, is_open: false },
        qa_enabled: qaEnabled,
      }),
    });
    renderDetail();
    expect(await screen.findByRole('heading', { name: /Live Q&A/ })).toBeInTheDocument();

    qaEnabled = false;
    vi.setSystemTime(new Date('2027-01-10T03:05:00Z'));
    fireEvent(document, new Event('visibilitychange'));
    await waitFor(() => expect(screen.queryByRole('heading', { name: /Live Q&A/ })).toBeNull());
  });

  it('shows admins the capacity and confirmed attendees above the shared spots remaining row', async () => {
    mockApi({
      user: makeUser({ role: 'admin' }),
      eventFor: () => makeEvent({
        starts_at: '2027-12-11T02:00:00Z',
        ends_at: '2027-12-11T10:00:00Z',
        registration_closes_at: '2027-12-10T10:00:00Z',
        registration_window: { opens_at: null, closes_at: '2027-12-10T10:00:00Z', is_open: true },
        capacity: 120,
        registered_count: 80,
        seats_remaining: 40,
        viewer: { ...makeEvent().viewer!, can_manage: true },
      }),
    });
    renderDetail();

    const aside = within(await screen.findByRole('complementary', { name: 'Event registration' }));
    const capacity = aside.getByText('Confirmed attendees').closest('dl')!;
    expect(within(capacity).getByText('80')).toBeInTheDocument();
    expect(within(capacity).getByText('120')).toBeInTheDocument();
    // The same spots remaining row and bar as everyone else.
    expect(aside.getByText('Spots remaining').nextElementSibling).toHaveTextContent('40');
    expect(aside.getByRole('progressbar', { name: 'Spots taken' })).toHaveAttribute('aria-valuetext', '80 of 120');
    expect(screen.getByRole('link', { name: 'Manage event' })).toHaveAttribute('href', '/admin/events/ev-1');
  });

  it('shows a canceled event without registration and with a calendar update', async () => {
    mockApi({
      user: makeUser(),
      eventFor: () => makeEvent({
        status: 'cancelled',
        cancelled_at: '2026-12-01T00:00:00Z',
        cancellation_reason: 'Venue unavailable',
        starts_at: '2027-12-11T02:00:00Z',
        ends_at: '2027-12-11T10:00:00Z',
        registration_window: { opens_at: null, closes_at: null, is_open: false },
        speaker_application_window: { enabled: true, closes_at: null, is_open: false },
      }),
    });
    renderDetail();

    const aside = within(await screen.findByRole('complementary', { name: 'Event details' }));
    expect(screen.getByText('Canceled', { selector: '[data-slot="event-status"]' })).toBeInTheDocument();
    expect(screen.getByRole('alert')).toHaveTextContent('Venue unavailable');
    expect(aside.queryByRole('button', { name: /Apply to attend/ })).toBeNull();
    expect(aside.queryByRole('link', { name: /speaker proposal/i })).toBeNull();
    expect(aside.getByRole('button', { name: /Update your calendar/ })).toBeInTheDocument();
    expect(screen.queryByText(/announced soon/)).toBeNull();
    expect(screen.queryByRole('region', { name: 'Participation actions' })).not.toBeInTheDocument();
  });
});

describe('event feedback QR destination', () => {
  const scrollIntoView = vi.fn();
  const originalScroll = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'scrollIntoView');
  const programList = { data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } };

  beforeEach(() => {
    clearCsrfToken();
    scrollIntoView.mockReset();
    Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', {
      configurable: true,
      value: scrollIntoView,
    });
  });

  afterEach(() => {
    if (originalScroll) Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', originalScroll);
    else Reflect.deleteProperty(HTMLElement.prototype, 'scrollIntoView');
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  function openEvent(
    initialEntry: string,
    viewer: EventView['viewer'],
    options: { guest?: boolean; program?: Promise<Response>; feedback?: Promise<Response> } = {},
  ) {
    const event = makeEvent({
      status: 'completed',
      starts_at: new Date(Date.now() - 172_800_000).toISOString(),
      ends_at: new Date(Date.now() - 86_400_000).toISOString(),
      viewer,
    });
    const requests = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/auth/bootstrap') {
        return Response.json({
          authenticated: !options.guest,
          user: options.guest ? null : makeUser(),
          csrf_token: 'csrf-feedback-test',
        });
      }
      if (url === '/api/v1/me') return Response.json(makeUser());
      if (url === '/api/v1/events/ev-1') return Response.json(event);
      if (url.startsWith('/api/v1/events/ev-1/program') && options.program) return (await options.program).clone();
      if (url.endsWith('/my-feedback') && options.feedback) return (await options.feedback).clone();
      if (url.includes('/photos') || url.includes('/venue-map')) return Response.json({}, { status: 404 });
      return Response.json(programList);
    });
    render(
      <AuthProvider>
        <MemoryRouter initialEntries={[initialEntry]}>
          <Link to="/events/ev-1#feedback">Jump to feedback</Link>
          <Routes><Route path="/events/:eventId" element={<EventDetailPage />} /></Routes>
        </MemoryRouter>
      </AuthProvider>,
    );
    return requests;
  }

  function pendingResponse() {
    let resolve!: (response: Response) => void;
    const promise = new Promise<Response>((send) => { resolve = send; });
    return { promise, resolve };
  }

  it('waits for the program and feedback form before scrolling a direct link once', async () => {
    const program = pendingResponse();
    const feedback = pendingResponse();
    const requests = openEvent('/events/ev-1#feedback', viewerWithAttendee('reg-1', 'registered'), {
      program: program.promise,
      feedback: feedback.promise,
    });
    await screen.findByText('Loading feedback form…');
    expect(scrollIntoView).not.toHaveBeenCalled();
    program.resolve(Response.json(programList));
    await waitFor(() => expect(requests.mock.calls.some(([input]) => String(input).endsWith('/my-feedback'))).toBe(true));
    expect(scrollIntoView).not.toHaveBeenCalled();

    feedback.resolve(Response.json({
      can_submit: true,
      closes_at: new Date(Date.now() + 86_400_000).toISOString(),
      event_feedback: null,
      session_feedbacks: {},
    }));
    expect(await screen.findByRole('heading', { name: 'Overall event feedback' })).toBeInTheDocument();
    const anchor = screen.getByRole('region', { name: 'Event feedback' });
    expect(anchor).toHaveAttribute('id', 'feedback');
    expect(scrollIntoView.mock.contexts).toEqual([anchor]);

    fireEvent.click(screen.getByRole('link', { name: 'Jump to feedback' }));
    expect(scrollIntoView).toHaveBeenCalledTimes(1);
  });

  it('leaves a plain URL alone and scrolls if a member changes the hash', async () => {
    const requests = openEvent('/events/ev-1', null);
    await screen.findByRole('heading', { name: 'Rust Summit Hanoi' });
    expect(screen.queryByRole('region', { name: 'Event feedback' })).toBeNull();
    expect(scrollIntoView).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('link', { name: 'Jump to feedback' }));
    expect(await screen.findByText('Only attendees with a confirmed spot can submit feedback for this event.')).toBeInTheDocument();
    expect(scrollIntoView.mock.contexts).toEqual([screen.getByRole('region', { name: 'Event feedback' })]);
    expect(requests.mock.calls.some(([input]) => String(input).endsWith('/my-feedback'))).toBe(false);
  });

  it('scrolls guests to the sign-in notice and keeps the feedback destination in the return link', async () => {
    const requests = openEvent('/events/ev-1#feedback', null, { guest: true });
    const anchor = await screen.findByRole('region', { name: 'Event feedback' });
    const signIn = await within(anchor).findByRole('link', { name: 'Sign in' });
    expect(new URL(signIn.getAttribute('href')!, window.location.origin).searchParams.get('next'))
      .toBe('/events/ev-1?feedback=1');
    expect(scrollIntoView.mock.contexts).toEqual([anchor]);
    expect(requests.mock.calls.some(([input]) => String(input).endsWith('/my-feedback'))).toBe(false);
  });
});
