import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import App from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { ChunkErrorBoundary } from '../layout/ChunkErrorBoundary';
import {
  CHUNK_RELOAD_PREFIX,
  clearChunkReloadMarker,
  handleVitePreloadError,
  isChunkLoadError,
} from '../../lib/lazyRoute';
import { extractPresignedDownloadUrl } from '../../lib/submissionFilesApi';
import { clearSession, saveSession } from '../../lib/storage';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { AdminEventsPage } from '../../pages/admin/AdminEventsPage';
import { AdminNotificationsPage } from '../../pages/admin/AdminNotificationsPage';
import { AdminReviewQueuePage } from '../../pages/admin/AdminReviewQueuePage';
import { ApplyToSpeakPage } from '../../pages/me/ApplyToSpeakPage';
import {
  isActiveAttendeeParticipationStatus,
  type AdminEmailView,
  type AdminEventSummaryView,
  type AdminEventView,
  type AdminSpeakerSubmissionSummaryView,
  type EventView,
} from '../../types/api';

function jsonResponse(body: unknown, status = 200) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

function makePublicEvent(overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-1',
    title: 'Rust Systems Workshop',
    description: 'Chi tiết sự kiện Rust.',
    status: 'published',
    starts_at: '2027-09-10T02:00:00Z',
    ends_at: '2027-09-10T06:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'Hội trường B',
      venue_address: 'Hà Nội',
      online_url: null,
    },
    capacity: 50,
    registered_count: 50,
    seats_remaining: 0,
    registration_closes_at: null,
    registration_window: {
      closes_at: null,
      is_open: true,
      waitlist_available: true,
    },
    cancellation_deadline: null,
    speaker_application_window: {
      enabled: true,
      closes_at: null,
      is_open: true,
    },
    speaker_materials_closes_at: null,
    max_speakers: 5,
    approved_speaker_count: 1,
    banner_version: '0',
    banner: null,
    published_at: '2027-01-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    created_at: '2027-01-01T00:00:00Z',
    updated_at: '2027-01-01T00:00:00Z',
    viewer: null,
    ...overrides,
  };
}

function makeAdminEvent(overrides: Partial<AdminEventView> = {}): AdminEventView {
  return {
    ...makePublicEvent(),
    venue_capacity_limit: null,
    general_registered_count: 50,
    extra_registered_count: 0,
    total_registered_count: 50,
    allocated_extra_count: 0,
    active_allocated_extra_count: 0,
    effective_capacity: 50,
    eligible_general_pending_count: 4,
    stalled_pending_count: 0,
    stale_pending_count: 0,
    pending_application_count: 4,
    waitlisted_count: 7,
    ...overrides,
  };
}

function makeAdminEventSummary(overrides: Partial<AdminEventSummaryView> = {}): AdminEventSummaryView {
  const full = makeAdminEvent();
  return {
    id: full.id,
    title: full.title,
    status: full.status,
    starts_at: full.starts_at,
    ends_at: full.ends_at,
    timezone: full.timezone,
    location: full.location,
    capacity: full.capacity,
    registered_count: full.registered_count,
    seats_remaining: full.seats_remaining,
    registration_closes_at: full.registration_closes_at,
    registration_window: full.registration_window,
    cancellation_deadline: full.cancellation_deadline,
    speaker_application_window: full.speaker_application_window,
    speaker_materials_closes_at: full.speaker_materials_closes_at,
    max_speakers: full.max_speakers,
    approved_speaker_count: full.approved_speaker_count,
    banner_version: full.banner_version,
    banner: full.banner,
    published_at: full.published_at,
    cancelled_at: full.cancelled_at,
    cancellation_reason: full.cancellation_reason,
    created_at: full.created_at,
    updated_at: full.updated_at,
    venue_capacity_limit: full.venue_capacity_limit,
    general_registered_count: full.general_registered_count,
    extra_registered_count: full.extra_registered_count,
    total_registered_count: full.total_registered_count,
    allocated_extra_count: full.allocated_extra_count,
    active_allocated_extra_count: full.active_allocated_extra_count,
    effective_capacity: full.effective_capacity,
    eligible_general_pending_count: full.eligible_general_pending_count,
    stalled_pending_count: full.stalled_pending_count,
    stale_pending_count: full.stale_pending_count,
    pending_application_count: full.pending_application_count,
    waitlisted_count: full.waitlisted_count,
    ...overrides,
  };
}

describe('Finding 16 contracts, drift fixes, lazy routes, and ChunkErrorBoundary', () => {
  beforeEach(() => {
    clearSession();
    try {
      window.sessionStorage.clear();
    } catch {
      // Ignore restricted storage
    }
  });

  afterEach(() => {
    cleanup();
    clearSession();
    vi.restoreAllMocks();
  });

  it('fixes AdminEmailView 6-field drift on AdminNotificationsPage (event link, last_error_code, failed_at, 0 inline styles)', async () => {
    saveSession('admin-jwt', 3600);
    const rows: AdminEmailView[] = [
      {
        id: 'em-failed-1',
        notification_type: 'event_published',
        status: 'failed',
        recipient_email: 'u***@example.com',
        attempts: 3,
        last_error_code: 'smtp_421_transient',
        last_error: '421 Service not available',
        event: { id: 'ev-99', title: 'Hội thảo Rust Hệ Thống' },
        created_at: '2026-11-18T01:00:00Z',
        sent_at: null,
        failed_at: '2026-11-18T09:30:00Z',
        skipped_reason: null,
      },
      {
        id: 'em-no-event',
        notification_type: 'admin_stalled_pending_alert',
        status: 'sent',
        recipient_email: 'a***@example.com',
        attempts: 1,
        last_error_code: null,
        last_error: null,
        event: null,
        created_at: '2026-11-18T02:00:00Z',
        sent_at: '2026-11-18T02:01:00Z',
        failed_at: null,
        skipped_reason: null,
      },
    ];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/api/v1/admin/email-notifications')) {
        return jsonResponse({
          data: rows,
          meta: { page: 1, page_size: 20, total_items: 2, total_pages: 1 },
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/notifications']}>
        <Routes>
          <Route path="/admin/notifications" element={<AdminNotificationsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const eventLink = await screen.findByRole('link', { name: 'Hội thảo Rust Hệ Thống' });
    expect(eventLink).toHaveAttribute('href', '/admin/events/ev-99');
    expect(screen.getByText('smtp_421_transient')).toBeInTheDocument();
    expect(screen.getByText('421 Service not available')).toBeInTheDocument();

    const failedRow = screen.getByText('u***@example.com').closest('tr')!;
    // 2026-11-18T09:30:00Z in Asia/Ho_Chi_Minh is 18/11/2026, 16:30 (failed_at, not created_at 08:00)
    expect(within(failedRow).getByText('18/11/2026, 16:30')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('fixes AdminEventSummaryView waitlisted_count badge on AdminEventsPage', async () => {
    saveSession('admin-jwt', 3600);
    const items: AdminEventSummaryView[] = [
      makeAdminEventSummary({
        id: 'ev-wait-1',
        title: 'Sự kiện Có Danh Sách Chờ',
        pending_application_count: 4,
        waitlisted_count: 7,
      }),
    ];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/api/v1/admin/events')) {
        return jsonResponse({
          data: items,
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <Routes>
          <Route path="/admin/events" element={<AdminEventsPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('4 chờ duyệt')).toBeInTheDocument();
    expect(screen.getByText('7 danh sách chờ')).toBeInTheDocument();
  });

  it('fixes AdminEventDetailPage waitlist stat card, filter option, null-safe attendee email, and submissions fallback badges', async () => {
    saveSession('admin-jwt', 3600);
    const pubEv = makePublicEvent({ id: 'ev-det-1', title: 'Sự Kiện Chi Tiết', status: 'draft' });
    const adminSub: AdminSpeakerSubmissionSummaryView = {
      id: 'sub-1',
      event: {
        id: 'ev-det-1',
        title: 'Sự Kiện Chi Tiết',
        status: 'published',
        starts_at: '2027-09-10T02:00:00Z',
        ends_at: '2027-09-10T06:00:00Z',
        timezone: 'Asia/Ho_Chi_Minh',
      },
      applicant: {
        id: 'u-spk',
        name: 'Nguyễn Speaker',
        email: 'spk@example.com',
        headline: null,
        bio: null,
        github_url: null,
        linkedin_url: null,
        website_url: null,
      },
      topic_title: 'Async Rust Internals',
      tags: ['rust'],
      status: 'pending',
      effective_status: 'pending',
      has_file: false,
      session_starts_at: null,
      session_ends_at: null,
      session_room: null,
      slides_shared_publicly: false,
      attendee_fallback: {
        requested: true,
        intent_status: 'requested',
        effective_status: 'requested',
        outcome_reason: null,
        activated_registration_id: null,
      },
      submitted_at: '2027-01-05T00:00:00Z',
      reviewed_at: null,
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith('/api/v1/events/ev-det-1')) {
        return jsonResponse(pubEv);
      }
      if (url.endsWith('/api/v1/admin/events/ev-det-1/publish') && init?.method === 'POST') {
        return jsonResponse(
          makeAdminEvent({
            id: 'ev-det-1',
            title: 'Sự Kiện Chi Tiết',
            status: 'published',
            pending_application_count: 6,
            waitlisted_count: 9,
          }),
        );
      }
      if (url.includes('/capacity')) {
        return jsonResponse({ error: 'not_found' }, 404);
      }
      if (url.includes('/extra-slots')) {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
        });
      }
      if (url.includes('/registrations')) {
        return jsonResponse({
          data: [
            {
              id: 'reg-null-email',
              status: 'registered',
              effective_status: 'registered',
              capacity_source: 'general',
              applied_at: '2027-01-02T00:00:00Z',
              registered_at: '2027-01-03T00:00:00Z',
              checked_in_at: null,
              check_in_method: null,
              attendee: {
                id: 'u-att-1',
                name: 'Lê Ẩn Email',
                email: null,
                status: 'active',
              },
              application: null,
              review: {
                can_approve: false,
                can_approve_with_priority_override: false,
                can_reject: false,
                approve_blocked_reason: 'not_pending',
              },
            },
          ],
          summary: {
            waitlisted: 9,
            pending: 6,
            registered: 40,
            checked_in: 0,
            rejected: 0,
            cancelled: 0,
            capacity: 50,
            seats_remaining: 10,
            base_capacity: 50,
            general_registered: 40,
            extra_registered: 0,
            allocated_extra: 0,
            active_allocated_extra: 0,
            expired_extra: 0,
            effective_capacity: 50,
            stalled_pending: 0,
            stale_pending_count: 0,
          },
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        });
      }
      if (url.includes('/admin/speaker-submissions')) {
        return jsonResponse({
          data: [adminSub],
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        });
      }
      return jsonResponse({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
      });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/events/ev-det-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Lê Ẩn Email')).toBeInTheDocument();
    const row = screen.getByText('Lê Ẩn Email').closest('tr')!;
    expect(within(row).getByText('—')).toBeInTheDocument();

    // Stat card for waitlist + link
    expect(screen.getByText('Danh sách chờ')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Quản lý danh sách chờ' })).toHaveAttribute(
      'href',
      '/admin/waitlist?event_id=ev-det-1',
    );
    const statusFilter = screen.getByLabelText('Lọc trạng thái người tham dự') as HTMLSelectElement;
    expect(statusFilter.querySelector('option[value="waitlisted"]')?.textContent).toBe(
      'Danh sách chờ (9)',
    );

    // Submissions tab shows attendee_fallback badge
    fireEvent.click(screen.getByRole('tab', { name: /Đề xuất diễn giả/i }));
    expect(await screen.findByText('Đã đăng ký dự phòng tham dự')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('renders attendee_fallback badge on AdminReviewQueuePage and simplifies DownloadUrlView extraction', async () => {
    saveSession('admin-jwt', 3600);
    expect(
      extractPresignedDownloadUrl({
        url: 'https://example.test/legacy',
        download_url: 'https://example.test/canonical',
        expires_at: '2027-01-01T00:00:00Z',
      }),
    ).toBe('https://example.test/canonical');

    const subWithFallback: AdminSpeakerSubmissionSummaryView = {
      id: 'sub-q-1',
      event: {
        id: 'ev-1',
        title: 'Event Q',
        status: 'published',
        starts_at: '2027-09-10T02:00:00Z',
        ends_at: '2027-09-10T06:00:00Z',
        timezone: 'Asia/Ho_Chi_Minh',
      },
      applicant: {
        id: 'u-1',
        name: 'Phạm Hoàng',
        email: 'hoang@example.com',
        headline: null,
        bio: null,
        github_url: null,
        linkedin_url: null,
        website_url: null,
      },
      topic_title: 'Zero-Drift Contracts',
      tags: [],
      status: 'rejected',
      effective_status: 'rejected',
      has_file: false,
      session_starts_at: null,
      session_ends_at: null,
      session_room: null,
      slides_shared_publicly: false,
      attendee_fallback: {
        requested: false,
        intent_status: 'activated',
        effective_status: 'activated',
        outcome_reason: 'created_waitlisted',
        activated_registration_id: 'reg-w-1',
      },
      submitted_at: '2027-01-01T00:00:00Z',
      reviewed_at: '2027-01-02T00:00:00Z',
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/api/v1/admin/speaker-submissions')) {
        return jsonResponse({
          data: [subWithFallback],
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/review']}>
        <Routes>
          <Route path="/admin/review" element={<AdminReviewQueuePage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Zero-Drift Contracts')).toBeInTheDocument();
    expect(screen.getByText('Đã tạo đơn tham dự dự phòng')).toBeInTheDocument();
  });

  it('blocks waitlisted attendees on ApplyToSpeakPage with leave-waitlist guidance before form entry', async () => {
    expect(isActiveAttendeeParticipationStatus('registered')).toBe(true);
    expect(isActiveAttendeeParticipationStatus('pending')).toBe(true);
    expect(isActiveAttendeeParticipationStatus('waitlisted')).toBe(true);
    expect(isActiveAttendeeParticipationStatus('rejected')).toBe(false);
    expect(isActiveAttendeeParticipationStatus('cancelled')).toBe(false);
    expect(isActiveAttendeeParticipationStatus(null)).toBe(false);

    saveSession('wl-jwt', 3600);
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return jsonResponse({
          id: 'u-wl',
          email: 'wl@example.com',
          name: 'Waitlisted User',
          role: 'user',
          status: 'active',
          email_verified: true,
          created_at: '2026-01-01T00:00:00Z',
          email_ownership: { status: 'proven', verified_at: null },
          verification: { status: 'verified', method: 'email_link', verified_at: null },
          pending_email_change: null,
          avatar_version: '0',
          avatar: null,
          mfa_enabled: false,
          mfa_enabled_at: null,
          headline: null,
          default_speaker_bio: null,
          github_url: null,
          linkedin_url: null,
          website_url: null,
        });
      }
      if (url === '/api/v1/events/ev-wl') {
        return jsonResponse(
          makePublicEvent({
            id: 'ev-wl',
            viewer: {
              can_manage: false,
              can_join_waitlist: false,
              participation: {
                type: 'attendee',
                status: 'waitlisted',
                effective_status: 'waitlisted',
                registration_id: 'reg-wl-1',
                submission_id: null,
                waitlist_position: 3,
              },
            },
          }),
        );
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-wl/apply']}>
          <Routes>
            <Route path="/events/:eventId/apply" element={<ApplyToSpeakPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    expect(
      await screen.findByText(/Bạn đang nằm trong danh sách chờ tham dự cho sự kiện này/i),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('link', { name: 'Quay lại sự kiện để rời danh sách chờ' }),
    ).toHaveAttribute('href', '/events/ev-wl');
    expect(screen.queryByLabelText(/Tiêu đề chủ đề/i)).not.toBeInTheDocument();
  });

  it('guards lazy /admin/events for guests & non-admins and resolves Suspense for authenticated admins', async () => {
    // 1. Guest redirects to /login without rendering admin route
    vi.spyOn(globalThis, 'fetch').mockImplementation(() =>
      jsonResponse({ error: 'unauthorized' }, 401),
    );
    const guestView = render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <App />
      </MemoryRouter>,
    );
    expect(await screen.findByRole('heading', { name: /Đăng nhập/i })).toBeInTheDocument();
    guestView.unmount();
    vi.restoreAllMocks();

    // 2. Non-admin member is blocked by RequireAdmin before lazy route mounts
    saveSession('member-jwt', 3600);
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return jsonResponse({
          id: 'u-mem',
          email: 'member@example.com',
          name: 'Member',
          role: 'user',
          status: 'active',
          email_verified: true,
          created_at: '2026-01-01T00:00:00Z',
          email_ownership: { status: 'proven', verified_at: null },
          verification: { status: 'verified', method: 'email_link', verified_at: null },
          pending_email_change: null,
          avatar_version: '0',
          avatar: null,
          mfa_enabled: false,
          mfa_enabled_at: null,
          headline: null,
          default_speaker_bio: null,
          github_url: null,
          linkedin_url: null,
          website_url: null,
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });
    const memberView = render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <App />
      </MemoryRouter>,
    );
    expect(await screen.findByText('Không có quyền truy cập')).toBeInTheDocument();
    memberView.unmount();
    clearSession();
    vi.restoreAllMocks();

    // 3. Authenticated admin resolves lazy route inside Suspense
    saveSession('admin-jwt', 3600);
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return jsonResponse({
          id: 'u-adm',
          email: 'admin@example.com',
          name: 'Admin',
          role: 'admin',
          status: 'active',
          email_verified: true,
          created_at: '2026-01-01T00:00:00Z',
          email_ownership: { status: 'proven', verified_at: null },
          verification: { status: 'verified', method: 'admin_manual', verified_at: null },
          pending_email_change: null,
          avatar_version: '0',
          avatar: null,
          mfa_enabled: true,
          mfa_enabled_at: '2026-01-02T00:00:00Z',
          headline: null,
          default_speaker_bio: null,
          github_url: null,
          linkedin_url: null,
          website_url: null,
        });
      }
      if (url.startsWith('/api/v1/admin/events')) {
        return jsonResponse({
          data: [makeAdminEventSummary({ id: 'ev-lazy-1', title: 'Lazy Admin Event' })],
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        });
      }
      return jsonResponse({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
    });

    render(
      <MemoryRouter initialEntries={['/admin/events']}>
        <App />
      </MemoryRouter>,
    );
    expect(await screen.findByText('Lazy Admin Event')).toBeInTheDocument();
  });

  it('handles ChunkErrorBoundary single reload, CSP-safe recovery card, reset on route change, and vite:preloadError', () => {
    expect(isChunkLoadError(new TypeError('Failed to fetch dynamically imported module'))).toBe(true);
    expect(isChunkLoadError(new Error('Unable to preload CSS for /assets/foo.css'))).toBe(true);
    expect(isChunkLoadError(new Error('Normal business error'))).toBe(false);

    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const reloadSpy = vi.fn();
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...window.location, pathname: '/admin/events', reload: reloadSpy },
    });

    function ThrowChunk({ shouldThrow }: { shouldThrow: boolean }) {
      if (shouldThrow) {
        throw new TypeError('Failed to fetch dynamically imported module: /assets/admin-123.js');
      }
      return <div>Loaded cleanly</div>;
    }

    // 1. First failure triggers single auto-reload and marks sessionStorage
    const view1 = render(
      <MemoryRouter>
        <ChunkErrorBoundary resetKey="/admin/events">
          <ThrowChunk shouldThrow />
        </ChunkErrorBoundary>
      </MemoryRouter>,
    );
    expect(reloadSpy).toHaveBeenCalledTimes(1);
    expect(window.sessionStorage.getItem(`${CHUNK_RELOAD_PREFIX}/admin/events`)).toBe('1');
    view1.unmount();

    // 2. Second failure on same pathname does NOT reload again and renders CSP-safe recovery UI
    const { container, rerender } = render(
      <MemoryRouter>
        <ChunkErrorBoundary resetKey="/admin/events">
          <ThrowChunk shouldThrow />
        </ChunkErrorBoundary>
      </MemoryRouter>,
    );
    expect(reloadSpy).toHaveBeenCalledTimes(1);
    expect(screen.getByText('Không thể tải trang')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Tải lại trang' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Quay lại Sự kiện' })).toHaveAttribute('href', '/events');
    expect(container.querySelector('[style]')).toBeNull();

    // 3. Changing resetKey clears boundary error state cleanly
    rerender(
      <MemoryRouter>
        <ChunkErrorBoundary resetKey="/events">
          <ThrowChunk shouldThrow={false} />
        </ChunkErrorBoundary>
      </MemoryRouter>,
    );
    expect(screen.getByText('Loaded cleanly')).toBeInTheDocument();

    // 4. vite:preloadError prevents default once on first attempt, then allows boundary fallback after reload
    clearChunkReloadMarker('/admin/events');
    const firstPreload = new Event('vite:preloadError', { cancelable: true });
    handleVitePreloadError(firstPreload);
    expect(firstPreload.defaultPrevented).toBe(true);
    expect(reloadSpy).toHaveBeenCalledTimes(2);

    const secondPreload = new Event('vite:preloadError', { cancelable: true });
    handleVitePreloadError(secondPreload);
    expect(secondPreload.defaultPrevented).toBe(false);
    expect(reloadSpy).toHaveBeenCalledTimes(2);

    consoleErrorSpy.mockRestore();
  });
});
