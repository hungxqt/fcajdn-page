import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { CheckInHistoryResponse, CheckInResponse, EventSummaryView } from '../../types/api';

function makeEvent(overrides: Partial<EventSummaryView> = {}): EventSummaryView {
  const now = Date.now();
  const startsAt = new Date(now + 60 * 60 * 1000).toISOString(); // starts in 1h -> check-in window is open!
  const endsAt = new Date(now + 4 * 60 * 60 * 1000).toISOString();
  return {
    id: 'ev-1',
    title: 'Vietnam Rust Meetup',
    status: 'published',
    starts_at: startsAt,
    ends_at: endsAt,
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'Hall A',
      venue_address: 'District 1, HCMC',
      online_url: null,
    },
    capacity: 100,
    registered_count: 42,
    seats_remaining: 58,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: true, closes_at: null, is_open: false },
    speaker_materials_closes_at: null,
    max_speakers: 5,
    approved_speaker_count: 3,
    banner_version: '0',
    banner: null,
    published_at: '2026-11-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    series: null,
    topic_tags: [],
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-01T00:00:00Z',
    ...overrides,
  };
}

function makeAdminUser() {
  return {
    id: 'u-admin',
    email: 'admin@example.com',
    name: 'Quản Trị Viên',
    role: 'admin',
    status: 'active',
    email_verified: true,
    created_at: '2026-01-01T00:00:00Z',
  };
}

function emptyHistory(overrides: Partial<CheckInHistoryResponse> = {}): CheckInHistoryResponse {
  return {
    data: [],
    meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
    next_cursor: null,
    summary: {
      checked_in_total: 0,
      checked_in_attendees: 0,
      checked_in_speakers: 0,
    },
    ...overrides,
  };
}

describe('Admin Manual Check-in & Attendance History (Task 5)', () => {
  beforeEach(() => {
    clearCsrfToken();
    localStorage.clear();
    sessionStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('guards /admin/check-in for admins only and exposes Check-in links in AppShell and AdminEventDetailPage', async () => {
    // 1. Regular user blocked
    setCsrfToken('csrf-user');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-regular',
            email: 'user@example.com',
            name: 'Regular User',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const userRender = render(
      <MemoryRouter initialEntries={['/admin/check-in']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Access denied')).toBeInTheDocument();
    expect(screen.queryByLabelText(/Ticket code/i)).toBeNull();
    userRender.unmount();

    // 2. Admin sees Check-in link in AdminEventDetailPage and AppShell sidebar
    vi.restoreAllMocks();
    setCsrfToken('csrf-admin');
    const ev1 = makeEvent();
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeAdminUser()), { status: 200 });
      }
      if (url === '/api/v1/events/ev-1' || url === '/api/v1/admin/events/ev-1') {
        return new Response(
          JSON.stringify({ ...ev1, description: 'Chi tiết sự kiện', viewer: null }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-1/registrations')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/speaker-submissions')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
          }),
          { status: 200 },
        );
      }
      if (url.endsWith('/notification-summary')) {
        return new Response(
          JSON.stringify({
            event_id: 'ev-1',
            outbox_status: null,
            outbox_attempts: null,
            fanout_cursor: null,
            fanout_upper_bound: null,
            recipients_created: null,
            total: 0,
            pending: 0,
            sending: 0,
            sent: 0,
            failed: 0,
            skipped: 0,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Vietnam Rust Meetup', level: 1 })).toBeInTheDocument();
    const sidebarNav = screen.getByRole('complementary', { name: 'Admin navigation' });
    expect(sidebarNav.querySelector('a[href="/admin/check-in"]')).not.toBeNull();

    const detailCheckInLinks = screen
      .getAllByRole('link', { name: /Check-in/i })
      .filter((el) => el.getAttribute('href') === '/admin/check-in?event_id=ev-1');
    expect(detailCheckInLinks.length).toBeGreaterThanOrEqual(1);
  });

  it('preselects event from URL without submitting, normalizes leading-zero ID on Enter, distinguishes checked_in vs already_checked_in vs errors, and filters/refreshes history', async () => {
    setCsrfToken('csrf-admin');
    const ev1 = makeEvent();
    const postBodies: unknown[] = [];
    const historyUrls: string[] = [];
    let checkedInOnce = false;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeAdminUser()), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/events?')) {
        return new Response(
          JSON.stringify({
            data: [ev1],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1' || url === '/api/v1/admin/events/ev-1') {
        return new Response(
          JSON.stringify({ ...ev1, description: 'Desc', viewer: null }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-1/check-ins' && init?.method === 'POST') {
        const parsed = JSON.parse(String(init.body)) as { method: string; ticket_id: string };
        postBodies.push(parsed);

        if (parsed.ticket_id === 'FFFFFFFFFFFFFFFFFFFF') {
          return new Response(
            JSON.stringify({
              error: 'ticket_not_found',
              description: 'Ticket not found',
            }),
            { status: 404 },
          );
        }

        const payload: CheckInResponse = {
          result: checkedInOnce ? 'already_checked_in' : 'checked_in',
          ticket_id: '00129C10BD63E08452AC',
          participant: { name: 'Lê Minh Khoa', type: 'speaker' },
          check_in: {
            id: 'ci-1',
            checked_in_at: '2026-12-20T01:15:00Z',
            method: 'manual',
            checked_in_by: { id: 'u-admin', name: 'Quản Trị Viên' },
          },
        };
        checkedInOnce = true;
        return new Response(JSON.stringify(payload), {
          status: payload.result === 'checked_in' ? 201 : 200,
        });
      }
      if (url === '/api/v1/admin/events/ev-1/check-ins/progress') {
        return new Response(JSON.stringify({
          checked_in_attendees: 0,
          confirmed_attendees: 0,
          checked_in_speakers: checkedInOnce ? 1 : 0,
          approved_speakers: 1,
        }), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/events/ev-1/check-ins')) {
        historyUrls.push(url);
        return new Response(
          JSON.stringify(
            checkedInOnce
              ? {
                  data: [
                    {
                      id: 'ci-1',
                      ticket_id: '00129C10BD63E08452AC',
                      participant: { name: 'Lê Minh Khoa', type: 'speaker' },
                      checked_in_at: '2026-12-20T01:15:00Z',
                      method: 'manual',
                      checked_in_by: { id: 'u-admin', name: 'Quản Trị Viên' },
                    },
                  ],
                  meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
                  summary: {
                    checked_in_total: 1,
                    checked_in_attendees: 0,
                    checked_in_speakers: 1,
                  },
                }
              : emptyHistory(),
          ),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/check-in?event_id=ev-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Vietnam Rust Meetup' })).toBeInTheDocument();
    expect(postBodies).toHaveLength(0);

    const input = screen.getByLabelText(/Ticket code/i) as HTMLInputElement;
    expect(input.maxLength).toBe(64);
    expect(input.getAttribute('autocorrect')).toBe('off');
    expect(input.getAttribute('spellcheck')).toBe('false');

    // Invalid input rejected locally with aria-invalid + aria-describedby
    fireEvent.change(input, { target: { value: '0012-9C10-BD63-E084-52AG' } });
    fireEvent.submit(input.closest('form')!);
    expect(input).toHaveAttribute('aria-invalid', 'true');
    expect(input.getAttribute('aria-describedby')).toBeTruthy();
    expect(postBodies).toHaveLength(0);

    // Valid leading-zero grouped lowercase ID normalized on Enter / form submit
    fireEvent.change(input, { target: { value: '  0012-9c10-bd63-e084-52ac  ' } });
    fireEvent.submit(input.closest('form')!);

    await waitFor(() => {
      expect(postBodies).toEqual([
        { method: 'manual', ticket_id: '00129C10BD63E08452AC' },
      ]);
    });
    const successHeading = await screen.findByText('Check-in successful');
    expect(successHeading).toBeInTheDocument();
    await waitFor(() => expect(successHeading.closest('section')).toHaveFocus());
    expect(screen.getAllByText('Lê Minh Khoa').length).toBeGreaterThanOrEqual(1);

    fireEvent.click(screen.getByRole('button', { name: 'Scan next code' }));
    await waitFor(() => expect(input).toHaveFocus());

    // Duplicate submission shows Checked in with original time
    fireEvent.change(input, { target: { value: '00129C10BD63E08452AC' } });
    fireEvent.submit(input.closest('form')!);

    const duplicateHeading = await screen.findByRole('heading', { name: 'Checked in' });
    expect(duplicateHeading.closest('section')).toHaveTextContent(/12\/20\/2026, 08:15 AM/);

    // Unknown / wrong-event ticket shows generic error without leaking another event/person
    fireEvent.change(input, { target: { value: 'FFFF-FFFF-FFFF-FFFF-FFFF' } });
    fireEvent.submit(input.closest('form')!);

    expect(
      await screen.findByText(/No valid ticket was found for the selected event/i),
    ).toBeInTheDocument();

    // Filter history by speaker role & manual refresh
    const filterSelect = screen.getByLabelText(/Filter check-ins by role/i);
    fireEvent.change(filterSelect, { target: { value: 'speaker' } });
    await waitFor(() => {
      expect(historyUrls.some((u) => u.includes('type=speaker'))).toBe(true);
    });

    const beforeRefreshCount = historyUrls.length;
    fireEvent.click(screen.getByRole('button', { name: /Refresh list/i }));
    await waitFor(() => {
      expect(historyUrls.length).toBeGreaterThan(beforeRefreshCount);
    });
  });

  it('explains unavailable check-in window for closed/cancelled events and handles server check_in_unavailable', async () => {
    setCsrfToken('csrf-admin');
    const cancelledEvent = makeEvent({
      id: 'ev-cancelled',
      title: 'Cancelled Summit',
      status: 'cancelled',
    });
    const earlyEvent = makeEvent({
      id: 'ev-early',
      title: 'Current Conference',
      status: 'published',
      starts_at: new Date(Date.now() - 3600 * 1000).toISOString(),
      ends_at: new Date(Date.now() + 3600 * 1000).toISOString(),
    });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeAdminUser()), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/events?')) {
        return new Response(
          JSON.stringify({
            data: [cancelledEvent, earlyEvent],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-cancelled' || url === '/api/v1/admin/events/ev-cancelled') {
        return new Response(
          JSON.stringify({ ...cancelledEvent, description: 'Desc', viewer: null }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-early' || url === '/api/v1/admin/events/ev-early') {
        return new Response(
          JSON.stringify({ ...earlyEvent, description: 'Desc', viewer: null }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-cancelled/check-ins')) {
        return new Response(
          JSON.stringify(
            emptyHistory({
              summary: { checked_in_total: 3, checked_in_attendees: 2, checked_in_speakers: 1 },
            }),
          ),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-early/check-ins' && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            error: 'check_in_unavailable',
            description: 'Check-in is not open yet',
            errors: { reason: 'not_open' },
          }),
          { status: 409 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-early/check-ins')) {
        return new Response(JSON.stringify(emptyHistory()), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    const cancelledView = render(
      <MemoryRouter initialEntries={['/admin/check-in?event_id=ev-cancelled']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Cancelled Summit' })).toBeInTheDocument();
    expect(screen.getByText(/Event was canceled/i)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Check-in$/i })).not.toBeInTheDocument();
    // Attendance history summary remains viewable on closed events
    expect(screen.getByText('3')).toBeInTheDocument();
    cancelledView.unmount();

    render(
      <MemoryRouter initialEntries={['/admin/check-in?event_id=ev-early']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Current Conference' })).toBeInTheDocument();
    const input = screen.getByLabelText(/Ticket code/i);
    fireEvent.change(input, { target: { value: '7A2F-9C10-BD63-E084-52AC' } });
    fireEvent.submit(input.closest('form')!);

    expect(
      await screen.findByText(/Check-in opens two hours before the event starts/i),
    ).toBeInTheDocument();
  });

  it('enforces synchronous in-flight guard and supports lost-response timeout retry without hidden POST retries', async () => {
    setCsrfToken('csrf-admin');
    const ev1 = makeEvent();
    let postCalls = 0;
    let resolveFirstPost: ((res: Response) => void) | null = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeAdminUser()), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/events?')) {
        return new Response(
          JSON.stringify({
            data: [ev1],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1' || url === '/api/v1/admin/events/ev-1') {
        return new Response(
          JSON.stringify({ ...ev1, description: 'Desc', viewer: null }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-1/check-ins' && init?.method === 'POST') {
        postCalls += 1;
        if (postCalls === 1) {
          return new Promise<Response>((resolve) => {
            resolveFirstPost = resolve;
          });
        }
        return new Response(
          JSON.stringify({
            result: 'already_checked_in',
            ticket_id: '7A2F9C10BD63E08452AC',
            participant: { name: 'Phạm Thu Hà', type: 'attendee' },
            check_in: {
              id: 'ci-retry',
              checked_in_at: '2026-12-20T01:20:00Z',
              method: 'manual',
              checked_in_by: { id: 'u-admin', name: 'Quản Trị Viên' },
            },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-1/check-ins')) {
        return new Response(JSON.stringify(emptyHistory()), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/check-in?event_id=ev-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Vietnam Rust Meetup' })).toBeInTheDocument();
    const input = screen.getByLabelText(/Ticket code/i) as HTMLInputElement;
    const form = input.closest('form')!;

    fireEvent.change(input, { target: { value: '7A2F-9C10-BD63-E084-52AC' } });
    // Two synchronous submits in the same tick -> synchronous ref guard allows only 1 POST!
    fireEvent.submit(form);
    fireEvent.submit(form);
    expect(postCalls).toBe(1);

    // Resolve first POST as 408 timeout -> must NOT auto-retry, must show exact retry message and preserve input
    await act(async () => {
      resolveFirstPost?.(
        new Response(JSON.stringify({ error: 'http_408', description: 'Request Timeout' }), {
          status: 408,
        }),
      );
    });

    expect(postCalls).toBe(1);
    expect(
      await screen.findByText('Result not confirmed. Retry with the same ticket code.'),
    ).toBeInTheDocument();
    expect(input.value).toBe('7A2F-9C10-BD63-E084-52AC');

    // Explicit retry resolves via idempotent endpoint
    fireEvent.click(screen.getByRole('button', { name: /Retry with the same ticket code/i }));
    await waitFor(() => {
      expect(postCalls).toBe(2);
    });
    expect(await screen.findByText('Checked in')).toBeInTheDocument();
    expect(screen.getByText('Phạm Thu Hà')).toBeInTheDocument();
  });

  it('aborts/ignores stale history reads on event switch while keeping in-flight write bound to original event', async () => {
    setCsrfToken('csrf-admin');
    const ev1 = makeEvent({ id: 'ev-1', title: 'Event Alpha' });
    const ev2 = makeEvent({ id: 'ev-2', title: 'Event Beta' });

    let resolveEv1Post: ((res: Response) => void) | null = null;
    let resolveSlowEv1History: ((res: Response) => void) | null = null;
    let ev1HistoryCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeAdminUser()), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/events?')) {
        return new Response(
          JSON.stringify({
            data: [ev1, ev2],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1' || url === '/api/v1/admin/events/ev-1') {
        return new Response(
          JSON.stringify({ ...ev1, description: 'Alpha', viewer: null }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-2' || url === '/api/v1/admin/events/ev-2') {
        return new Response(
          JSON.stringify({ ...ev2, description: 'Beta', viewer: null }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-1/check-ins' && init?.method === 'POST') {
        return new Promise<Response>((resolve) => {
          resolveEv1Post = resolve;
        });
      }
      if (url.startsWith('/api/v1/admin/events/ev-1/check-ins')) {
        ev1HistoryCalls += 1;
        if (ev1HistoryCalls === 1) {
          return new Promise<Response>((resolve) => {
            resolveSlowEv1History = resolve;
          });
        }
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'ci-alpha',
                ticket_id: '7A2F9C10BD63E08452AC',
                participant: { name: 'Người Của Alpha', type: 'attendee' },
                checked_in_at: '2026-12-20T01:25:00Z',
                method: 'manual',
                checked_in_by: { id: 'u-admin', name: 'Quản Trị Viên' },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
            summary: { checked_in_total: 1, checked_in_attendees: 1, checked_in_speakers: 0 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-2/check-ins')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'ci-beta',
                ticket_id: 'BBBBBBBBBBBBBBBBBBBB',
                participant: { name: 'Người Của Beta', type: 'speaker' },
                checked_in_at: '2026-12-20T01:10:00Z',
                method: 'qr',
                checked_in_by: { id: 'u-admin', name: 'Quản Trị Viên' },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
            summary: { checked_in_total: 1, checked_in_attendees: 0, checked_in_speakers: 1 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/check-in?event_id=ev-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Event Alpha' })).toBeInTheDocument();

    // Start write on Event Alpha
    const input = screen.getByLabelText(/Ticket code/i);
    fireEvent.change(input, { target: { value: '7A2F-9C10-BD63-E084-52AC' } });
    fireEvent.submit(input.closest('form')!);

    // Switch to Event Beta while Event Alpha history GET and POST are still in flight
    fireEvent.click(screen.getByRole('button', { name: /Change event/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Select Event Beta/i }));
    expect(await screen.findByRole('heading', { name: 'Event Beta' })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Change event' })).toHaveFocus());
    expect(await screen.findByText('Người Của Beta')).toBeInTheDocument();

    // Late history response from Event Alpha arrives -> must NOT overwrite Event Beta
    await act(async () => {
      resolveSlowEv1History?.(
        new Response(
          JSON.stringify({
            data: [
              {
                id: 'ci-stale',
                ticket_id: '11111111111111111111',
                participant: { name: 'Stale Alpha Row', type: 'attendee' },
                checked_in_at: '2026-12-20T01:00:00Z',
                method: 'manual',
                checked_in_by: { id: 'u-admin', name: 'Quản Trị Viên' },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
            summary: { checked_in_total: 1, checked_in_attendees: 1, checked_in_speakers: 0 },
          }),
          { status: 200 },
        ),
      );
    });
    expect(screen.queryByText('Stale Alpha Row')).toBeNull();
    expect(screen.getByText('Người Của Beta')).toBeInTheDocument();

    // Event Alpha POST finishes while viewing Event Beta -> must NOT display on Event Beta
    await act(async () => {
      resolveEv1Post?.(
        new Response(
          JSON.stringify({
            result: 'checked_in',
            ticket_id: '7A2F9C10BD63E08452AC',
            participant: { name: 'Người Của Alpha', type: 'attendee' },
            check_in: {
              id: 'ci-alpha',
              checked_in_at: '2026-12-20T01:25:00Z',
              method: 'manual',
              checked_in_by: { id: 'u-admin', name: 'Quản Trị Viên' },
            },
          }),
          { status: 201 },
        ),
      );
    });
    expect(screen.queryByText('Người Của Alpha')).toBeNull();

    // Switching back to Event Alpha shows its preserved check-in result AND refreshes Event Alpha history
    fireEvent.click(screen.getByRole('button', { name: /Change event/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Select Event Alpha/i }));
    expect(await screen.findByRole('heading', { name: 'Event Alpha' })).toBeInTheDocument();
    expect(await screen.findByText('Check-in successful')).toBeInTheDocument();
    expect((await screen.findAllByText('Người Của Alpha')).length).toBeGreaterThanOrEqual(1);
    expect(ev1HistoryCalls).toBeGreaterThanOrEqual(2);
  });
});

describe('UX5 selected event in AppShell', () => {
  it.each([
    ['admin', 'event_id'],
    ['admin', 'event'],
    ['user', 'event_id'],
    ['user', 'event'],
  ])('keeps one role-appropriate event link for %s via %s', async (role, param) => {
    const user = { ...makeAdminUser(), role, mfa_enabled: true };
    const event = { ...makeEvent(), description: 'Gate check', viewer: null, staff_role: 'check_in_staff' };
    const chooserRequests: URL[] = [];
    setCsrfToken('csrf-check-in');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname === '/api/v1/me') return Response.json(user);
      if (url.pathname === '/api/v1/auth/bootstrap') {
        return Response.json({ authenticated: true, user, csrf_token: 'csrf-check-in' });
      }
      if (url.pathname === '/api/v1/admin/events' || url.pathname === '/api/v1/me/staff-events') {
        if (url.searchParams.has('sort')) chooserRequests.push(url);
        return Response.json({
          data: [event],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
        });
      }
      if (url.pathname === '/api/v1/events/ev-1') return Response.json(event);
      if (url.pathname.endsWith('/check-ins/progress')) {
        return Response.json({
          checked_in_attendees: 0, confirmed_attendees: 0, checked_in_speakers: 0, approved_speakers: 0,
        });
      }
      if (url.pathname.endsWith('/check-ins')) return Response.json(emptyHistory());
      return Response.json({}, { status: 404 });
    });
    const rendered = render(
      <MemoryRouter initialEntries={[`/admin/check-in?${param}=ev-1`]}>
        <AuthProvider><AppRoutes /></AuthProvider>
      </MemoryRouter>,
    );
    try {
      expect(await screen.findByRole('heading', { name: event.title })).toBeInTheDocument();
      expect(screen.getByRole('button', { name: /scan qr with camera/i })).toBeEnabled();
      await waitFor(() => expect(chooserRequests.some((url) =>
        url.pathname === (role === 'admin' ? '/api/v1/admin/events' : '/api/v1/me/staff-events')
        && url.searchParams.get('sort') === 'check_in_priority')).toBe(true));
      if (role === 'admin') {
        expect(screen.getAllByRole('link', { name: 'Event details' })).toHaveLength(1);
        expect(screen.getByRole('link', { name: 'Event details' })).toHaveAttribute('href', '/admin/events/ev-1');
        const eventPages = screen.getByRole('navigation', { name: 'Event pages' });
        expect(within(eventPages).getByRole('link', { name: 'Check-in', current: 'page' }))
          .toHaveAttribute('href', `/admin/check-in?${param}=ev-1`);
      } else {
        expect(screen.getByRole('link', { name: 'Public page' })).toHaveAttribute('href', '/events/ev-1');
        expect(screen.queryByRole('link', { name: 'Event details' })).not.toBeInTheDocument();
      }
    } finally {
      rendered.unmount();
      vi.restoreAllMocks();
      clearCsrfToken();
      localStorage.clear();
      sessionStorage.clear();
    }
  });
});
