import { useEventStream } from '../../hooks/useEventStream';
import { MyStaffEventsPage } from '../../pages/me/MyStaffEventsPage';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';

vi.mock('../../hooks/useEventStream', () => ({ useEventStream: vi.fn(), useEventStreamSubscriptions: vi.fn() }));

const STAFF_EVENT = {
  id: 'ev-staff-1',
  title: 'Staffed Summit',
  status: 'published',
  starts_at: new Date(Date.now() + 30 * 60_000).toISOString(),
  ends_at: new Date(Date.now() + 3 * 3600_000).toISOString(),
  timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'in_person', venue_name: 'Main Hall', venue_address: null, online_url: null },
  capacity: 100,
  banner_version: '0',
  banner: null,
  staff_role: 'check_in_staff',
  assigned_at: '2026-11-01T00:00:00Z',
  pending_application_count: null,
};

describe('Finding 23: Scoped Event Staff UI', () => {
  beforeEach(() => {
    clearCsrfToken();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
    cleanup();
  });

  it('allows check_in_staff into /me/staff-events and /admin/check-in while denying /admin/registrations', async () => {
    setCsrfToken('csrf-staff');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-staff',
            email: 'staff@example.com',
            name: 'Gate Staff Member',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/staff-events')) {
        const page = Number(new URL(url, 'https://example.test').searchParams.get('page') ?? '1');
        return new Response(
          JSON.stringify({
            data: [STAFF_EVENT],
            meta: { page, page_size: 20, total_pages: 2, total_items: 21 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const portal = render(
      <MemoryRouter initialEntries={['/me/staff-events']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    const eventLink = await screen.findByRole('link', { name: 'Staffed Summit' });
    expect(eventLink).toHaveAttribute('href', '/events/ev-staff-1');
    expect(screen.queryByRole('link', { name: 'View public page' })).toBeNull();
    const [top, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(top.compareDocumentPosition(eventLink) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bottom.compareDocumentPosition(eventLink) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    expect(screen.getAllByText('Check-in staff').length).toBeGreaterThanOrEqual(2);
    expect(screen.getByRole('link', { name: /Open check-in/i })).toHaveAttribute(
      'href',
      '/admin/check-in?event_id=ev-staff-1',
    );
    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    await waitFor(() => expect(top.parentElement).toHaveFocus());
    expect(bottom).toHaveTextContent('Page 2 of 2');
    portal.unmount();

    // Check-in page renders for check_in_staff via /me/staff-events
    const checkInView = render(
      <MemoryRouter initialEntries={['/admin/check-in']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('heading', { name: /Event check-in/i })).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: /Select Staffed Summit/i })).toBeInTheDocument();
    checkInView.unmount();

    // Co-organizer-only /admin/registrations blocks pure check_in_staff
    render(
      <MemoryRouter initialEntries={['/admin/registrations']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Access denied')).toBeInTheDocument();
  });

  it('lets global admins assign and revoke event staff in AdminEventDetailPage', async () => {
    setCsrfToken('csrf-admin');
    let staffRows = [
      {
        id: 'st-1',
        event_id: 'ev-admin-1',
        staff_role: 'co_organizer',
        status: 'active',
        is_currently_eligible: true,
        ineligible_reason: null,
        user: { id: 'u-2', name: 'Co Organizer One', email: 'co@example.com', status: 'active' },
        granted_by: { id: 'u-admin', name: 'Global Admin' },
        revoked_by: null,
        revoked_at: null,
        created_at: '2026-11-01T00:00:00Z',
        updated_at: '2026-11-01T00:00:00Z',
      },
    ];

    const assignBodies: unknown[] = [];
    const revokeCalls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-admin',
            email: 'admin@example.com',
            name: 'Global Admin',
            role: 'admin',
            status: 'active',
            email_verified: true,
            mfa_enabled: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-admin-1') {
        return new Response(
          JSON.stringify({
            ...STAFF_EVENT,
            id: 'ev-admin-1',
            title: 'Managed Event',
            description: 'Details',
            selection_criteria_note: null,
            registered_count: 10,
            seats_remaining: 90,
            registration_opens_at: null,
            registration_closes_at: null,
            registration_window: { opens_at: null, closes_at: null, is_open: true },
            speaker_application_window: { enabled: false, closes_at: null, is_open: false },
            speaker_materials_closes_at: null,
            max_speakers: null,
            approved_speaker_count: 0,
            published_at: '2026-11-01T00:00:00Z',
            cancelled_at: null,
            cancellation_reason: null,
            has_recap: false,
            has_recording: false,
            recap_markdown: null,
            recording_url: null,
            intake_questions: [],
            created_at: '2026-11-01T00:00:00Z',
            updated_at: '2026-11-01T00:00:00Z',
            viewer: null,
            venue_capacity_limit: 100,
            stale_pending_count: 0,
            pending_application_count: 0,
            finalized_at: null,
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-admin-1/registrations') ||
          url.startsWith('/api/v1/admin/speaker-submissions')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-admin-1/notification-summary') {
        return new Response(
          JSON.stringify({
            event_id: 'ev-admin-1',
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
      if (url.startsWith('/api/v1/admin/events/ev-admin-1/staff?')) {
        return new Response(
          JSON.stringify({
            data: staffRows,
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: staffRows.length },
            summary: {
              active_check_in_staff: staffRows.filter((s) => s.staff_role === 'check_in_staff').length,
              active_co_organizers: staffRows.filter((s) => s.staff_role === 'co_organizer').length,
              revoked: 0,
            },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-admin-1/staff' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body ?? '{}'));
        assignBodies.push(body);
        const created = {
          id: 'st-2',
          event_id: 'ev-admin-1',
          staff_role: body.staff_role,
          status: 'active',
          is_currently_eligible: true,
          ineligible_reason: null,
          user: { id: 'u-3', name: 'New Gate Staff', email: body.email, status: 'active' },
          granted_by: { id: 'u-admin', name: 'Global Admin' },
          revoked_by: null,
          revoked_at: null,
          created_at: '2026-11-02T00:00:00Z',
          updated_at: '2026-11-02T00:00:00Z',
        };
        staffRows = [...staffRows, created];
        return new Response(JSON.stringify(created), { status: 201 });
      }
      if (url === '/api/v1/admin/events/ev-admin-1/staff/st-1/revoke' && init?.method === 'POST') {
        revokeCalls.push('st-1');
        staffRows = staffRows.filter((s) => s.id !== 'st-1');
        return new Response(
          JSON.stringify({
            id: 'st-1',
            event_id: 'ev-admin-1',
            staff_role: 'co_organizer',
            status: 'revoked',
            is_currently_eligible: false,
            ineligible_reason: 'revoked',
            user: { id: 'u-2', name: 'Co Organizer One', email: 'co@example.com', status: 'active' },
            granted_by: { id: 'u-admin', name: 'Global Admin' },
            revoked_by: { id: 'u-admin', name: 'Global Admin' },
            revoked_at: '2026-11-02T01:00:00Z',
            created_at: '2026-11-01T00:00:00Z',
            updated_at: '2026-11-02T01:00:00Z',
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1?tab=staff']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Co Organizer One')).toBeInTheDocument();

    fireEvent.change(screen.getByRole('textbox', { name: /Member email/ }), {
      target: { value: 'newgate@example.com' },
    });
    fireEvent.change(screen.getByLabelText(/Staff role/i), {
      target: { value: 'check_in_staff' },
    });
    fireEvent.click(screen.getByRole('button', { name: /^Assign$/i }));

    await waitFor(() => expect(assignBodies).toHaveLength(1));
    expect(assignBodies[0]).toEqual({ email: 'newgate@example.com', staff_role: 'check_in_staff' });
    expect((await screen.findAllByText(/New Gate Staff/i)).length).toBeGreaterThanOrEqual(1);

    const revokeBtns = screen.getAllByRole('button', { name: /Revoke access/i });
    fireEvent.click(revokeBtns[0]);
    fireEvent.click(await screen.findByRole('button', { name: /Confirm revoke/i }));
    await waitFor(() => expect(revokeCalls).toEqual(['st-1']));
  });
});


it.each(['initial search timer', 'assignment revoked'] as const)(
  'keeps staff pagination valid after the %s',
  async (scenario) => {
    const requests: URLSearchParams[] = [];
    const replies: Array<(response: Response) => void> = [];
    const response = (page: number, totalPages: number, title: string | null) => Response.json({
      data: title ? [{ ...STAFF_EVENT, title }] : [],
      meta: { page, page_size: 20, total_pages: totalPages, total_items: totalPages === 2 ? 21 : 20 },
    });
    let revoked = false;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const params = new URL(String(input), 'https://example.test').searchParams;
      requests.push(params);
      const page = Number(params.get('page'));
      if (revoked && page === 2) return new Promise<Response>((resolve) => replies.push(resolve));
      return response(page, revoked ? 1 : 2, page === 2 ? 'Final assignment' : 'Remaining assignments');
    });
    if (scenario === 'initial search timer') vi.useFakeTimers();
    try {
      await act(async () => {
        render(<MemoryRouter><MyStaffEventsPage /></MemoryRouter>);
      });
      expect(screen.getByRole('link', { name: 'Remaining assignments' })).toBeVisible();

      if (scenario === 'assignment revoked') {
        fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'summit' } });
        fireEvent.change(screen.getByLabelText('Filter by staff role'), { target: { value: 'check_in_staff' } });
        await waitFor(() => expect(requests.at(-1)?.get('q')).toBe('summit'));
        await screen.findByRole('link', { name: 'Remaining assignments' });
      }

      const [top] = screen.getAllByRole('navigation', { name: 'Pagination' });
      await act(async () => fireEvent.click(within(top).getByRole('button', { name: 'Next' })));
      expect(screen.getByRole('link', { name: 'Final assignment' })).toBeVisible();

      if (scenario === 'initial search timer') {
        await act(async () => vi.advanceTimersByTimeAsync(250));
        expect(screen.getByRole('link', { name: 'Final assignment' })).toBeVisible();
        expect(top).toHaveTextContent('Page 2 of 2');
        return;
      }

      revoked = true;
      const stream = vi.mocked(useEventStream).mock.calls.filter(([options]) =>
        options.topics.includes('me:staff')).pop()![0];
      await act(async () => stream.onResync?.({ reason: 'reconnected' }));
      expect(replies).toHaveLength(1);
      await act(async () => replies[0](response(2, 1, null)));
      expect(await screen.findByRole('link', { name: 'Remaining assignments' })).toBeVisible();
      expect(requests.at(-1)?.get('page')).toBe('1');
      expect(requests.at(-1)?.get('q')).toBe('summit');
      expect(requests.at(-1)?.get('staff_role')).toBe('check_in_staff');
    } finally {
      cleanup();
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  },
);
