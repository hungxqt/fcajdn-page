import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { ApplyToSpeakPage } from '../../pages/me/ApplyToSpeakPage';
import { MyEventsPage } from '../../pages/me/MyEventsPage';
import { EventParticipationView } from '../me/EventParticipationView';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { AdminRegistrationsQueuePage } from '../../pages/admin/AdminRegistrationsQueuePage';
import { AdminRegistrationDetailPage } from '../../pages/admin/AdminRegistrationDetailPage';
import { AdminUsersPage } from '../../pages/admin/AdminUsersPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';

const futureIso = (hoursOffset: number) =>
  new Date(Date.now() + hoursOffset * 3600 * 1000).toISOString();

const { mockUseAuth } = vi.hoisted(() => ({
  mockUseAuth: vi.fn(),
}));

vi.mock('../../context/AuthContext', () => ({
  useAuth: mockUseAuth,
  useOptionalAuth: mockUseAuth,
}));

function buildPublicEvent(overrides: Record<string, unknown> = {}) {
  return {
    id: 'ev-1',
    title: 'Rust & React Workshop',
    description: 'Chi tiết sự kiện',
    status: 'published',
    starts_at: futureIso(48),
    ends_at: futureIso(52),
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'online', online_url: null },
    capacity: 50,
    registered_count: 10,
    seats_remaining: 40,
    registration_closes_at: futureIso(47),
    registration_window: {
      is_open: true,
      closes_at: futureIso(47),
    },
    max_speakers: 5,
    approved_speaker_count: 1,
    speaker_application_window: {
      enabled: true,
      is_open: true,
      opens_at: futureIso(-24),
      closes_at: futureIso(24),
      max_speakers: 5,
      approved_speaker_count: 1,
    },
    viewer: {
      can_manage: false,
      participation: null,
    },
    ...overrides,
  };
}

describe('v1.4 Attendee Application & Admin Approval flows', () => {
  beforeEach(() => {
    setCsrfToken('csrf-test');
    mockUseAuth.mockReturnValue({
      user: { id: 'u-user', name: 'Nguyen Van A', email: 'a@example.com', role: 'user' },
      loading: false,
      isAdmin: false,
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('requires reason on EventDetailPage, shows pending state, and supports reapplication after withdrawal', async () => {
    let submittedReason: string | null = null;
    let withdrawn = false;

    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();

      if (url.startsWith('/api/v1/events/ev-1/program')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }),
          { status: 200 },
        );
      }

      if (url === '/api/v1/events/ev-1' || url === '/api/v1/admin/events/ev-1') {
        if (submittedReason && !withdrawn) {
          return new Response(
            JSON.stringify(
              buildPublicEvent({
                location: { type: 'online', online_url: null },
                viewer: {
                  can_manage: false,
                  participation: {
                    type: 'attendee',
                    status: 'pending',
                    registration_id: 'reg-1',
                  },
                },
              }),
            ),
            { status: 200 },
          );
        }
        return new Response(JSON.stringify(buildPublicEvent()), { status: 200 });
      }

      if (url.startsWith('/api/v1/me/registrations?event_id=ev-1')) {
        return new Response(
          JSON.stringify({
            data: withdrawn
              ? []
              : [
                  {
                    id: 'reg-prev',
                    status: 'cancelled',
                    effective_status: 'cancelled',
                    applied_at: futureIso(-5),
                    registered_at: null,
                    cancelled_at: null,
                    can_cancel_until: null,
                    application: {
                      reason: 'Đơn cũ quá ngắn gọn.',
                      reviewed_at: futureIso(-3),
                      review_note: 'Cần nêu rõ kinh nghiệm Rust.',
                    },
                    event: {
                      id: 'ev-1',
                      title: 'Rust & React Workshop',
                      status: 'published',
                      starts_at: futureIso(48),
                      ends_at: futureIso(52),
                      timezone: 'Asia/Ho_Chi_Minh',
                    },
                  },
                ],
            meta: { page: 1, page_size: 1, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }

      if (url === '/api/v1/events/ev-1/registrations' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body));
        submittedReason = body.reason;
        return new Response(
          JSON.stringify({
            id: 'reg-1',
            status: 'pending',
            effective_status: 'pending',
            applied_at: futureIso(0),
            registered_at: null,
            cancelled_at: null,
            can_cancel_until: null,
            application: { reason: body.reason, reviewed_at: null, review_note: null },
            event: {
              id: 'ev-1',
              title: 'Rust & React Workshop',
              status: 'published',
              starts_at: futureIso(48),
              ends_at: futureIso(52),
              timezone: 'Asia/Ho_Chi_Minh',
            },
          }),
          { status: 201 },
        );
      }

      if (url === '/api/v1/me/registrations/reg-1/cancel' && init?.method === 'POST') {
        withdrawn = true;
        return new Response(
          JSON.stringify({
            id: 'reg-1',
            status: 'cancelled',
            effective_status: 'cancelled',
            applied_at: futureIso(-1),
            registered_at: null,
            cancelled_at: futureIso(0),
            can_cancel_until: null,
            application: { reason: submittedReason, reviewed_at: null, review_note: null },
            event: {
              id: 'ev-1',
              title: 'Rust & React Workshop',
              status: 'published',
              starts_at: futureIso(48),
              ends_at: futureIso(52),
              timezone: 'Asia/Ho_Chi_Minh',
            },
          }),
          { status: 200 },
        );
      }

      return new Response(JSON.stringify({ error: 'not_found' }), { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <Routes>
          <Route path="/events/:eventId" element={<EventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Your previous application was withdrawn/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Apply again/i }));

    const reasonInput = await screen.findByLabelText(/Reason for attending/i);
    fireEvent.change(reasonInput, { target: { value: 'Quá ngắn' } });
    fireEvent.click(screen.getByRole('button', { name: /Submit registration/i }));

    expect(await screen.findByText(/at least 10 characters/i)).toBeInTheDocument();
    expect(submittedReason).toBeNull();

    fireEvent.change(reasonInput, {
      target: { value: 'Tôi đã làm việc với Rust 2 năm và muốn trao đổi về Loco.' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Submit registration/i }));

    const confirmation = await screen.findByRole('region', { name: 'Application submitted' });
    expect(confirmation).toHaveTextContent('Pending review');
    expect(within(confirmation).getByRole('link', { name: 'View my application' })).toHaveAttribute('href', '/me/events/ev-1');
    expect(screen.getAllByText(/^Pending review$/i).length).toBeGreaterThan(0);
    expect(screen.queryByText(/Online attendance link/i)).not.toBeInTheDocument();

    fireEvent.click(await screen.findByRole('button', { name: 'Withdraw application' }));
    const withdrawal = await screen.findByRole('dialog', { name: 'Withdraw application' });
    fireEvent.click(within(withdrawal).getByRole('button', { name: 'Withdraw application' }));

    await waitFor(() => {
      expect(screen.getByText(/Registration application withdrawn/i)).toBeInTheDocument();
    });
    expect(fetchMock).toHaveBeenCalled();
  }, 10000);

  it('keeps speaker proposals independent from a pending attendee application', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-1' || url === '/api/v1/admin/events/ev-1') {
        return new Response(
          JSON.stringify(
            buildPublicEvent({
              viewer: {
                can_manage: false,
                participation: {
                  type: 'attendee',
                  status: 'pending',
                  registration_id: 'reg-1',
                },
              },
            }),
          ),
          { status: 200 },
        );
      }
      return new Response(JSON.stringify({ error: 'not_found' }), { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/events/ev-1/apply']}>
        <Routes>
          <Route path="/events/:eventId/apply" element={<ApplyToSpeakPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Submit a talk' })).toBeInTheDocument();
    expect(screen.queryByText(/attendee application pending review for this event/i)).not.toBeInTheDocument();
  });

  it('renders My events and the event view: plain-text reason (XSS), legacy records, and withdraw vs cancel labels', async () => {
    const requestedUrls: string[] = [];
    const xssPayload = '<script>alert("xss")</script> Tôi muốn học Loco';

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'reg-pending',
                status: 'pending',
                effective_status: 'pending',
                applied_at: futureIso(-2),
                registered_at: null,
                cancelled_at: null,
                can_cancel_until: null,
                application: {
                  reason: xssPayload,
                  reviewed_at: null,
                  review_note: null,
                },
                event: {
                  id: 'ev-1',
                  title: 'Rust & React Workshop',
                  status: 'published',
                  starts_at: futureIso(48),
                  ends_at: futureIso(52),
                  timezone: 'Asia/Ho_Chi_Minh',
                },
              },
              {
                id: 'reg-legacy',
                status: 'registered',
                effective_status: 'registered',
                applied_at: futureIso(-10),
                registered_at: futureIso(-10),
                cancelled_at: null,
                can_cancel_until: futureIso(36),
                application: null,
                event: {
                  id: 'ev-2',
                  title: 'Legacy Confirmed Event',
                  status: 'published',
                  starts_at: futureIso(72),
                  ends_at: futureIso(76),
                  timezone: 'Asia/Ho_Chi_Minh',
                },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/speaker-submissions')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }),
          { status: 200 },
        );
      }
      return new Response(JSON.stringify({ error: 'not_found' }), { status: 404 });
    });

    const list = render(
      <MemoryRouter initialEntries={['/me']}>
        <Routes>
          <Route path="/me" element={<MyEventsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Rust & React Workshop')).toBeInTheDocument();
    // The list shows no application reasons; the payload must stay out of the DOM there.
    expect(screen.queryByText(xssPayload)).not.toBeInTheDocument();
    expect(list.container.querySelector('script')).toBeNull();
    expect(screen.getByText('Legacy Confirmed Event')).toBeInTheDocument();
    list.unmount();

    // Pending row: the reason is rendered as plain text, and the action is Withdraw.
    const pendingView = render(
      <MemoryRouter initialEntries={['/me/events/ev-1']}>
        <Routes>
          <Route path="/me/events/:eventId" element={<EventParticipationView />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByText(xssPayload)).toBeInTheDocument();
    expect(pendingView.container.querySelector('script')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Cancel registration' })).not.toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: /^Withdraw$/i }));
    expect(await screen.findByRole('dialog', { name: 'Withdraw application' })).toHaveTextContent('Withdrawing stops review of your application.');
    pendingView.unmount();

    // Legacy confirmed row (no application): Cancel registration, never Withdraw.
    render(
      <MemoryRouter initialEntries={['/me/events/ev-2']}>
        <Routes>
          <Route path="/me/events/:eventId" element={<EventParticipationView />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('button', { name: 'Cancel registration' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Withdraw$/i })).not.toBeInTheDocument();
    expect(requestedUrls.some((u) => u.startsWith('/api/v1/me/registrations'))).toBe(true);
  });

  it('shows AdminEventDetailPage separated counts, 4-status filter, and AdminRegistrationsQueuePage + DetailPage review actions', async () => {
    mockUseAuth.mockReturnValue({
      user: { id: 'u-admin', name: 'Admin', email: 'admin@example.com', role: 'admin' },
      loading: false,
      isAdmin: true,
    });

    let approveAttempts = 0;
    let rejectPayload: { review_note?: string } | null = null;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();

      if (url === '/api/v1/events/ev-1' || url === '/api/v1/admin/events/ev-1') {
        return new Response(
          JSON.stringify({
            ...buildPublicEvent({
              registered_count: 49,
              seats_remaining: 1,
              viewer: { can_manage: true, participation: null },
            }),
            created_at: futureIso(-100),
            updated_at: futureIso(-10),
          }),
          { status: 200 },
        );
      }

      if (url === '/api/v1/admin/events/ev-1/notification-summary') {
        return new Response(JSON.stringify({ total_sent: 0, total_failed: 0 }), { status: 200 });
      }

      if (url.startsWith('/api/v1/admin/events/ev-1/registrations')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'reg-1',
                status: 'pending',
                effective_status: 'pending',
                applied_at: futureIso(-2),
                registered_at: null,
                attendee: { id: 'u-1', name: 'Applicant One', email: 'one@example.com' },
                application: {
                  reason: 'Quan tâm sâu đến hệ thống backend.',
                  reviewed_by: null,
                  reviewed_at: null,
                  review_note: null,
                },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
            summary: {
              pending: 3,
              registered: 49,
              rejected: 2,
              cancelled: 1,
              capacity: 50,
              seats_remaining: 1,
            },
          }),
          { status: 200 },
        );
      }

      if (url.startsWith('/api/v1/admin/speaker-submissions')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }),
          { status: 200 },
        );
      }

      if (url.startsWith('/api/v1/admin/registrations?')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'reg-own',
                status: 'pending',
                effective_status: 'pending',
                applied_at: futureIso(-4),
                registered_at: null,
                cancelled_at: null,
                applicant: { id: 'u-admin', name: 'Admin', email: 'admin@example.com', status: 'active' },
                event: {
                  id: 'ev-1',
                  title: 'Rust & React Workshop',
                  status: 'published',
                  starts_at: futureIso(48),
                  capacity: 50,
                  registered_count: 49,
                  seats_remaining: 1,
                },
                application: {
                  reason: 'Đơn tự nộp của admin.',
                  reviewed_by: null,
                  reviewed_at: null,
                  review_note: null,
                },
                review: {
                  can_approve: false,
                  can_reject: false,
                  can_revoke: false,
                  approve_blocked_reason: 'own_application',
                  reject_blocked_reason: 'own_application',
                  revoke_blocked_reason: 'own_application',
                },
                has_checked_in: false,
                active_restriction: null,
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }

      if (url === '/api/v1/admin/registrations/reg-started') {
        return new Response(
          JSON.stringify({
            id: 'reg-started',
            status: 'pending',
            effective_status: 'application_expired',
            applied_at: futureIso(-12),
            registered_at: null,
            cancelled_at: null,
            applicant: { id: 'u-2', name: 'Tran Thi B', email: 'b@example.com', status: 'active' },
            event: {
              id: 'ev-started',
              title: 'Started Event',
              status: 'published',
              starts_at: futureIso(-1),
              capacity: 50,
              registered_count: 20,
              seats_remaining: 30,
            },
            application: {
              reason: 'Tôi muốn tham dự sự kiện đã bắt đầu này.',
              reviewed_by: null,
              reviewed_at: null,
              review_note: null,
            },
            review: {
              can_approve: false,
              can_reject: true,
              can_revoke: true,
              approve_blocked_reason: 'started',
              reject_blocked_reason: null,
              revoke_blocked_reason: null,
            },
            has_checked_in: false,
            active_restriction: null,
          }),
          { status: 200 },
        );
      }

      if (url === '/api/v1/admin/registrations/reg-started/reject' && init?.method === 'POST') {
        rejectPayload = JSON.parse(String(init.body));
        return new Response(
          JSON.stringify({
            id: 'reg-started',
            status: 'rejected',
            effective_status: 'rejected',
            applied_at: futureIso(-12),
            registered_at: null,
            cancelled_at: null,
            applicant: { id: 'u-2', name: 'Tran Thi B', email: 'b@example.com', status: 'active' },
            event: {
              id: 'ev-started',
              title: 'Started Event',
              status: 'published',
              starts_at: futureIso(-1),
              capacity: 50,
              registered_count: 20,
              seats_remaining: 30,
            },
            application: {
              reason: 'Tôi muốn tham dự sự kiện đã bắt đầu này.',
              reviewed_by: { id: 'u-admin', name: 'Admin' },
              reviewed_at: futureIso(0),
              review_note: rejectPayload?.review_note ?? null,
            },
            review: {
              can_approve: false,
              can_reject: false,
              can_revoke: false,
              approve_blocked_reason: 'not_pending',
              reject_blocked_reason: 'not_moderatable',
              revoke_blocked_reason: 'not_moderatable',
            },
            has_checked_in: false,
            active_restriction: null,
          }),
          { status: 200 },
        );
      }

      if (url === '/api/v1/admin/registrations/reg-race') {
        return new Response(
          JSON.stringify({
            id: 'reg-race',
            status: 'pending',
            effective_status: 'pending',
            applied_at: futureIso(-2),
            registered_at: null,
            cancelled_at: null,
            applicant: { id: 'u-3', name: 'Le Van C', email: 'c@example.com', status: 'active' },
            event: {
              id: 'ev-1',
              title: 'Rust & React Workshop',
              status: 'published',
              starts_at: futureIso(48),
              capacity: 50,
              registered_count: 49,
              seats_remaining: 1,
            },
            application: {
              reason: 'Tôi muốn tham gia buổi chia sẻ cuối tuần.',
              reviewed_by: null,
              reviewed_at: null,
              review_note: null,
            },
            review: {
              can_approve: approveAttempts === 0,
              can_reject: true,
              can_revoke: true,
              approve_blocked_reason: approveAttempts > 0 ? 'not_pending' : null,
              reject_blocked_reason: null,
              revoke_blocked_reason: null,
            },
            has_checked_in: false,
            active_restriction: null,
          }),
          { status: 200 },
        );
      }

      if (url === '/api/v1/admin/registrations/reg-race/approve' && init?.method === 'POST') {
        approveAttempts += 1;
        return new Response(
          JSON.stringify({ error: 'registration_not_pending', description: 'Already reviewed' }),
          { status: 409 },
        );
      }

      return new Response(JSON.stringify({ error: 'not_found' }), { status: 404 });
    });

    // 1. AdminEventDetailPage
    const eventDetail = render(
      <MemoryRouter initialEntries={['/admin/events/ev-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('option', { name: 'Pending review (3)' })).toBeInTheDocument();
    expect(screen.queryByText('Pending applications')).not.toBeInTheDocument();
    expect(screen.getByText('49/50')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Review applications' })).toHaveAttribute('href', '/admin/registrations?event_id=ev-1&status=pending');
    eventDetail.unmount();

    // 2. AdminRegistrationsQueuePage with own_application
    const queue = render(
      <MemoryRouter initialEntries={['/admin/registrations?event_id=ev-1']}>
        <Routes>
          <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Attendee review queue')).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: /Review application from/i })).toBeEnabled();
    expect(screen.queryByRole('button', { name: /Quick approve/i })).toBeNull();
    expect(screen.getByText(/cannot approve your own application/i)).toBeInTheDocument();
    queue.unmount();

    // 3. AdminRegistrationDetailPage with started/application_expired allowing reject
    const startedDetail = render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-started']}>
        <Routes>
          <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(
      (await screen.findAllByText(/The event has started, so this application cannot be approved/i)).length,
    ).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: /Approve application/i })).toBeDisabled();
    const rejectBtn = screen.getByRole('button', { name: /Reject application/i });
    expect(rejectBtn).toBeEnabled();

    fireEvent.click(rejectBtn);
    const rejectDialog = await screen.findByRole('dialog');
    const confirmRejectBtn = within(rejectDialog).getByRole('button', { name: /Confirm rejection/i });
    fireEvent.click(confirmRejectBtn);
    expect(await within(rejectDialog).findByText(/Enter a rejection reason/i)).toBeInTheDocument();

    fireEvent.change(within(rejectDialog).getByLabelText(/Rejection reason/i), {
      target: { value: 'Sự kiện đã bắt đầu trước khi đơn được xử lý.' },
    });
    fireEvent.click(confirmRejectBtn);
    expect(await screen.findByText(/Attendance application rejected/i)).toBeInTheDocument();
    expect(rejectPayload).toEqual({
      review_note: 'Sự kiện đã bắt đầu trước khi đơn được xử lý.',
      expected_status: 'pending',
    });
    startedDetail.unmount();

    // 4. AdminRegistrationDetailPage auto-refreshes state after 409 registration_not_pending on approve (a concurrent review)
    render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-race']}>
        <Routes>
          <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );
    const approveBtn = await screen.findByRole('button', { name: /Approve application/i });
    fireEvent.click(approveBtn);

    expect(
      (await screen.findAllByText(/no longer pending review/i)).length,
    ).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: /Approve application/i })).toBeDisabled();
  });

  it('enforces client online_url gate, event_cancelled pending helper, and registered_at cancel toast', async () => {
    let phase: 'pending_speaker' | 'cancelled_pending' | 'concurrent_approved' = 'pending_speaker';

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();

      if (url.startsWith('/api/v1/events/ev-1/program')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }),
          { status: 200 },
        );
      }

      if (url === '/api/v1/events/ev-1' || url === '/api/v1/admin/events/ev-1') {
        if (phase === 'pending_speaker') {
          return new Response(
            JSON.stringify(
              buildPublicEvent({
                location: { type: 'online', online_url: 'https://meet.example.com/should-hide' },
                viewer: {
                  can_manage: false,
                  participation: {
                    type: 'speaker',
                    status: 'pending',
                    submission_id: 'sub-1',
                  },
                },
              }),
            ),
            { status: 200 },
          );
        }
        if (phase === 'cancelled_pending') {
          return new Response(
            JSON.stringify(
              buildPublicEvent({
                status: 'cancelled',
                location: { type: 'online', online_url: 'https://meet.example.com/should-hide' },
                viewer: {
                  can_manage: false,
                  participation: {
                    type: 'attendee',
                    status: 'pending',
                    registration_id: 'reg-1',
                  },
                },
              }),
            ),
            { status: 200 },
          );
        }
        return new Response(
          JSON.stringify(
            buildPublicEvent({
              location: { type: 'online', online_url: 'https://meet.example.com/confirmed' },
              viewer: {
                can_manage: false,
                participation: {
                  type: 'attendee',
                  status: 'pending',
                  registration_id: 'reg-1',
                },
              },
            }),
          ),
          { status: 200 },
        );
      }

      if (url === '/api/v1/me/registrations/reg-1/cancel' && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            id: 'reg-1',
            status: 'cancelled',
            effective_status: 'cancelled',
            applied_at: futureIso(-2),
            registered_at: futureIso(-1),
            cancelled_at: futureIso(0),
            can_cancel_until: futureIso(36),
            application: null,
            event: {
              id: 'ev-1',
              title: 'Rust & React Workshop',
              status: 'published',
              starts_at: futureIso(48),
              ends_at: futureIso(52),
              timezone: 'Asia/Ho_Chi_Minh',
            },
          }),
          { status: 200 },
        );
      }

      return new Response(JSON.stringify({ error: 'not_found' }), { status: 404 });
    });

    // Pending speaker must not render online_url even if unexpectedly present
    const view1 = render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <Routes>
          <Route path="/events/:eventId" element={<EventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Speaker proposal')).toBeInTheDocument();
    expect(screen.getByText('Pending review')).toBeInTheDocument();
    expect(screen.queryByText(/Online attendance link/i)).not.toBeInTheDocument();
    view1.unmount();

    // A canceled event keeps the pending application state visible without exposing event access.
    phase = 'cancelled_pending';
    const view2 = render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <Routes>
          <Route path="/events/:eventId" element={<EventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Canceled')).toBeInTheDocument();
    expect(screen.queryByText(/Online attendance link/i)).not.toBeInTheDocument();
    view2.unmount();

    // Concurrent approval before withdraw: cancel returns registered_at != null => cancel toast
    phase = 'concurrent_approved';
    render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <Routes>
          <Route path="/events/:eventId" element={<EventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Withdraw application' }));
    const withdrawal = await screen.findByRole('dialog', { name: 'Withdraw application' });
    fireEvent.click(within(withdrawal).getByRole('button', { name: 'Withdraw application' }));

    expect(await screen.findByText(/Registration canceled/i)).toBeInTheDocument();
  });

  it('displays status_reason and pending_application_count on AdminUsersPage detail modal', async () => {
    mockUseAuth.mockReturnValue({
      user: { id: 'u-admin', name: 'Admin', email: 'admin@example.com', role: 'admin' },
      loading: false,
      isAdmin: true,
    });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/admin/users?')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'u-susp',
                email: 'susp@example.com',
                name: 'Suspended User',
                role: 'user',
                status: 'suspended',
                email_verified: true,
                created_at: futureIso(-100),
                status_reason: 'Vi phạm quy tắc sự kiện.',
                status_changed_at: futureIso(-10),
                last_login_at: futureIso(-20),
                email_verified_at: futureIso(-99),
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/users/u-susp') {
        return new Response(
          JSON.stringify({
            id: 'u-susp',
            email: 'susp@example.com',
            name: 'Suspended User',
            role: 'user',
            status: 'suspended',
            email_verified: true,
            created_at: futureIso(-100),
            status_reason: 'Vi phạm quy tắc sự kiện.',
            status_changed_at: futureIso(-10),
            last_login_at: futureIso(-20),
            email_verified_at: futureIso(-99),
            registration_count: 4,
            pending_application_count: 2,
            speaker_submission_count: 1,
          }),
          { status: 200 },
        );
      }
      return new Response(JSON.stringify({ error: 'not_found' }), { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users']}>
        <Routes>
          <Route path="/admin/users" element={<AdminUsersPage />} />
        </Routes>
      </MemoryRouter>,
    );

    fireEvent.click(await screen.findByRole('button', { name: /Details/i }));
    expect(await screen.findByText(/Suspended: Vi phạm quy tắc sự kiện\./i)).toBeInTheDocument();
    expect(screen.getByText(/Pending applications: 2/i)).toBeInTheDocument();
  });
});
