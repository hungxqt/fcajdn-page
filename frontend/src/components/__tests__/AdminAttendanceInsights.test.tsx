import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { AdminUserDetailPage } from '../../pages/admin/AdminUserDetailPage';
import { AdminRegistrationDetailPage } from '../../pages/admin/AdminRegistrationDetailPage';
import { AdminRegistrationsQueuePage } from '../../pages/admin/AdminRegistrationsQueuePage';
import { AdminWaitlistPage } from '../../pages/admin/AdminWaitlistPage';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { clearAvatarCache } from '../../lib/avatarCache';
import { clearSession, saveSession } from '../../lib/storage';
import type { AdminUserDetailView, AdminUserView } from '../../types/api';

function makeAdminMe(): AdminUserView {
  return {
    id: 'admin-1',
    email: 'admin@example.com',
    name: 'Quản Trị Viên',
    role: 'admin',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T02:00:00Z',
    status_reason: null,
    status_changed_at: null,
    deactivated_at: null,
    last_login_at: '2026-11-16T01:00:00Z',
    email_verified_at: '2026-11-01T02:05:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T02:05:00Z' },
    verification: {
      status: 'verified',
      method: 'email_link',
      verified_at: '2026-11-01T02:05:00Z',
    },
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
  };
}

describe('Feature 4: Admin Attendance History & Cutover-Safe No-Show Insights', () => {
  beforeEach(() => {
    clearSession();
    clearAvatarCache();
    saveSession('admin-jwt', 3600);
  });

  afterEach(() => {
    clearAvatarCache();
    vi.restoreAllMocks();
    clearSession();
  });

  it('renders AdminUserDetailPage attendance_summary counters, cutover rule caption, API-77 history table, and outcome filter resetting page to 1', async () => {
    const adminMe = makeAdminMe();
    const targetDetail: AdminUserDetailView = {
      id: 'user-att-1',
      email: 'member@example.com',
      name: 'Nguyễn Tham Dự',
      role: 'user',
      status: 'active',
      email_verified: true,
      created_at: '2026-10-01T02:00:00Z',
      status_reason: null,
      status_changed_at: null,
      deactivated_at: null,
      last_login_at: '2026-11-15T03:00:00Z',
      email_verified_at: '2026-10-01T02:10:00Z',
      email_ownership: { status: 'proven', verified_at: '2026-10-01T02:10:00Z' },
      verification: {
        status: 'verified',
        method: 'email_link',
        verified_at: '2026-10-01T02:10:00Z',
      },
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
      registration_count: 7,
      pending_application_count: 1,
      speaker_submission_count: 2,
      verification_audit: null,
      ownership_audit: null,
      attendance_summary: {
        checked_in_attendee_count: 4,
        checked_in_speaker_count: 1,
        tracked_completed_registered_count: 5,
        no_show_count: 1,
        last_checked_in_at: '2026-11-10T12:15:00Z',
      },
    };

    const attendanceQueries: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url === '/api/v1/admin/users/user-att-1') {
        return new Response(JSON.stringify(targetDetail), { status: 200 });
      }
      if (url === '/api/v1/admin/settings/email-ownership') {
        return new Response(
          JSON.stringify({
            require_email_ownership_for_password_reset: true,
            require_email_ownership_for_event_emails: true,
            updated_at: null,
            updated_by_user_id: null,
            recent_audits: [],
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/users/user-att-1/attendance')) {
        attendanceQueries.push(url);
        const parsed = new URL(url, 'https://example.test');
        const outcome = parsed.searchParams.get('outcome') ?? 'all';
        const page = Number(parsed.searchParams.get('page') ?? '1');

        if (outcome === 'no_show') {
          return new Response(
            JSON.stringify({
              data: [
                {
                  participation_id: 'part-ns-1',
                  participation_type: 'attendee',
                  participation_status: 'registered',
                  outcome: 'no_show',
                  checked_in_at: null,
                  check_in_method: null,
                  event: {
                    id: 'ev-ns-1',
                    title: 'Rust Systems Night #4',
                    status: 'completed',
                    starts_at: '2026-11-05T12:00:00Z',
                    ends_at: '2026-11-05T15:00:00Z',
                  },
                },
              ],
              meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
            }),
            { status: 200 },
          );
        }

        if (outcome === 'checked_in') {
          return new Response(
            JSON.stringify({
              data: [
                {
                  participation_id: 'part-ci-1',
                  participation_type: 'speaker',
                  participation_status: 'approved',
                  outcome: 'checked_in',
                  checked_in_at: '2026-11-10T12:15:00Z',
                  check_in_method: 'qr',
                  event: {
                    id: 'ev-ci-1',
                    title: 'PostgreSQL Tuning Day',
                    status: 'completed',
                    starts_at: '2026-11-10T12:00:00Z',
                    ends_at: '2026-11-10T15:00:00Z',
                  },
                },
              ],
              meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
            }),
            { status: 200 },
          );
        }

        const rows =
          page === 2
            ? [
                {
                  participation_id: 'part-ns-1',
                  participation_type: 'attendee',
                  participation_status: 'registered',
                  outcome: 'no_show',
                  checked_in_at: null,
                  check_in_method: null,
                  event: {
                    id: 'ev-ns-1',
                    title: 'Rust Systems Night #4',
                    status: 'completed',
                    starts_at: '2026-11-05T12:00:00Z',
                    ends_at: '2026-11-05T15:00:00Z',
                  },
                },
              ]
            : [
                {
                  participation_id: 'part-ci-1',
                  participation_type: 'speaker',
                  participation_status: 'approved',
                  outcome: 'checked_in',
                  checked_in_at: '2026-11-10T12:15:00Z',
                  check_in_method: 'qr',
                  event: {
                    id: 'ev-ci-1',
                    title: 'PostgreSQL Tuning Day',
                    status: 'completed',
                    starts_at: '2026-11-10T12:00:00Z',
                    ends_at: '2026-11-10T15:00:00Z',
                  },
                },
              ];

        return new Response(
          JSON.stringify({
            data: rows,
            meta: { page, page_size: 20, total_pages: 2, total_items: 21 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/users/user-att-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users/:userId" element={<AdminUserDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(
      await screen.findByRole('heading', { name: /Lịch sử điểm danh & Mức độ tham dự/i }),
    ).toBeInTheDocument();

    // Summary counters + cutover-safety explanation caption
    expect(screen.getByText('Đã check-in (Người tham dự)')).toBeInTheDocument();
    expect(screen.getByText('4')).toBeInTheDocument();
    expect(screen.getByText('Đã check-in (Diễn giả)')).toBeInTheDocument();
    expect(screen.getByText('Vắng mặt không hủy (No-show)')).toBeInTheDocument();
    expect(screen.getByText('1 / 5')).toBeInTheDocument();
    expect(
      screen.getByText(
        /Chỉ tính các sự kiện đã hoàn tất có tổ chức quét vé check-in và người dùng giữ suất đã duyệt mà không hủy trước hạn/i,
      ),
    ).toBeInTheDocument();

    // Initial API-77 load (outcome=all, page=1) + link to /admin/events/:eventId
    const evLink = await screen.findByRole('link', { name: 'PostgreSQL Tuning Day' });
    expect(evLink).toHaveAttribute('href', '/admin/events/ev-ci-1');
    expect(screen.getByText(/10\/11\/2026, 19:15 · QR/)).toBeInTheDocument();

    // Navigate to page 2
    fireEvent.click(screen.getByRole('button', { name: /Sau/i }));
    expect(await screen.findByRole('link', { name: 'Rust Systems Night #4' })).toHaveAttribute(
      'href',
      '/admin/events/ev-ns-1',
    );
    expect(attendanceQueries.some((q) => q.includes('outcome=all') && q.includes('page=2'))).toBe(
      true,
    );

    // Switching outcome filter resets pagination back to page=1!
    const outcomeSelect = screen.getByLabelText('Lọc kết quả điểm danh');
    fireEvent.change(outcomeSelect, { target: { value: 'checked_in' } });

    await waitFor(() => {
      expect(
        attendanceQueries.some((q) => q.includes('outcome=checked_in') && q.includes('page=1')),
      ).toBe(true);
    });
    expect(await screen.findByText('PostgreSQL Tuning Day')).toBeInTheDocument();

    fireEvent.change(outcomeSelect, { target: { value: 'no_show' } });
    await waitFor(() => {
      expect(
        attendanceQueries.some((q) => q.includes('outcome=no_show') && q.includes('page=1')),
      ).toBe(true);
    });
    expect(await screen.findByText('Rust Systems Night #4')).toBeInTheDocument();

    expect(container.textContent).not.toMatch(/Asia\/Ho_Chi_Minh|\bUTC\b|GMT\+7/);
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('renders accessible reliability badges linking to /admin/users/:id across Queue, Detail, and Waitlist pages without auto-disabling approval', async () => {
    const adminMe = makeAdminMe();

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(adminMe), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/registrations?')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'reg-new',
                status: 'pending',
                effective_status: 'pending',
                applied_at: '2026-12-01T10:00:00Z',
                registered_at: null,
                cancelled_at: null,
                applicant: { id: 'u-new', name: 'Người Mới', email: 'new@example.com', status: 'active' },
                applicant_attendance: {
                  checked_in_count: 0,
                  tracked_completed_registered_count: 0,
                  no_show_count: 0,
                },
                event: {
                  id: 'ev-1',
                  title: 'Systems Meetup',
                  status: 'published',
                  starts_at: '2026-12-25T12:00:00Z',
                  capacity: 50,
                  registered_count: 10,
                  seats_remaining: 40,
                },
                application: { reason: 'Muốn tìm hiểu thêm về hệ thống phân tán.', reviewed_by: null, reviewed_at: null, review_note: null },
                review: { can_approve: true, can_reject: true, approve_blocked_reason: null },
              },
              {
                id: 'reg-good',
                status: 'pending',
                effective_status: 'pending',
                applied_at: '2026-12-01T10:05:00Z',
                registered_at: null,
                cancelled_at: null,
                applicant: { id: 'u-good', name: 'Người Chăm Chỉ', email: 'good@example.com', status: 'active' },
                applicant_attendance: {
                  checked_in_count: 5,
                  tracked_completed_registered_count: 4,
                  no_show_count: 0,
                },
                event: {
                  id: 'ev-1',
                  title: 'Systems Meetup',
                  status: 'published',
                  starts_at: '2026-12-25T12:00:00Z',
                  capacity: 50,
                  registered_count: 10,
                  seats_remaining: 40,
                },
                application: { reason: 'Tham gia đều đặn các kỳ trước.', reviewed_by: null, reviewed_at: null, review_note: null },
                review: { can_approve: true, can_reject: true, approve_blocked_reason: null },
              },
              {
                id: 'reg-warn',
                status: 'pending',
                effective_status: 'pending',
                applied_at: '2026-12-01T10:10:00Z',
                registered_at: null,
                cancelled_at: null,
                applicant: { id: 'u-warn', name: 'Người Hay Vắng', email: 'warn@example.com', status: 'active' },
                applicant_attendance: {
                  checked_in_count: 2,
                  tracked_completed_registered_count: 5,
                  no_show_count: 3,
                },
                event: {
                  id: 'ev-1',
                  title: 'Systems Meetup',
                  status: 'published',
                  starts_at: '2026-12-25T12:00:00Z',
                  capacity: 50,
                  registered_count: 10,
                  seats_remaining: 40,
                },
                application: { reason: 'Lần này tôi đã sắp xếp lịch chắc chắn.', reviewed_by: null, reviewed_at: null, review_note: null },
                review: { can_approve: true, can_reject: true, approve_blocked_reason: null },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 3 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/registrations/reg-warn') {
        return new Response(
          JSON.stringify({
            id: 'reg-warn',
            status: 'pending',
            effective_status: 'pending',
            applied_at: '2026-12-01T10:10:00Z',
            registered_at: null,
            cancelled_at: null,
            applicant: { id: 'u-warn', name: 'Người Hay Vắng', email: 'warn@example.com', status: 'active' },
            applicant_attendance: {
              checked_in_count: 2,
              tracked_completed_registered_count: 5,
              no_show_count: 3,
            },
            event: {
              id: 'ev-1',
              title: 'Systems Meetup',
              status: 'published',
              starts_at: '2026-12-25T12:00:00Z',
              capacity: 50,
              registered_count: 10,
              seats_remaining: 40,
            },
            application: { reason: 'Lần này tôi đã sắp xếp lịch chắc chắn.', reviewed_by: null, reviewed_at: null, review_note: null },
            review: { can_approve: true, can_reject: true, approve_blocked_reason: null },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/waitlist')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'wl-1',
                event_id: 'ev-1',
                event_title: 'Systems Meetup',
                event_starts_at: '2026-12-25T12:00:00Z',
                event_status: 'published',
                event_capacity: 50,
                event_registered_count: 50,
                seats_remaining: 0,
                active_pending_count: 0,
                user: { id: 'u-wl', name: 'Ứng Viên Chờ', email: 'wl@example.com', status: 'active' },
                applicant_attendance: {
                  checked_in_count: 3,
                  tracked_completed_registered_count: 4,
                  no_show_count: 1,
                },
                status: 'waitlisted',
                effective_status: 'waitlisted',
                reason: 'Mong có cơ hội tham dự khi có chỗ trống.',
                source_type: 'direct',
                source_speaker_submission_id: null,
                waitlisted_at: '2026-12-02T09:00:00Z',
                fifo_position: 1,
                is_eligible_for_auto_promote: true,
                can_promote_fifo: true,
                can_promote_with_override: true,
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    // 1. AdminRegistrationsQueuePage
    const queueRender = render(
      <MemoryRouter initialEntries={['/admin/registrations']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const neutralBadge = await screen.findByRole('link', { name: /Chưa có lịch sử điểm danh/i });
    expect(neutralBadge).toHaveAttribute('href', '/admin/users/u-new');

    const positiveBadge = screen.getByRole('link', { name: /Điểm danh: 5 lần · 0 vắng mặt/i });
    expect(positiveBadge).toHaveAttribute('href', '/admin/users/u-good');

    const warningBadge = screen.getByRole('link', {
      name: /Điểm danh: 2 lần · Vắng mặt: 3\/5 sự kiện/i,
    });
    expect(warningBadge).toHaveAttribute('href', '/admin/users/u-warn');

    // Informational only: quick approve stays enabled even when no_show_count > 0!
    const quickApproveButtons = screen.getAllByRole('button', { name: /Duyệt nhanh/i });
    expect(quickApproveButtons).toHaveLength(3);
    for (const btn of quickApproveButtons) {
      expect(btn).toBeEnabled();
    }
    expect(queueRender.container.querySelector('[style]')).toBeNull();
    queueRender.unmount();

    // 2. AdminRegistrationDetailPage
    const detailRender = render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-warn']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const detailBadge = await screen.findByRole('link', {
      name: /Điểm danh: 2 lần · Vắng mặt: 3\/5 sự kiện/i,
    });
    expect(detailBadge).toHaveAttribute('href', '/admin/users/u-warn');
    expect(screen.getByRole('button', { name: /Phê duyệt đơn/i })).toBeEnabled();
    expect(detailRender.container.querySelector('[style]')).toBeNull();
    detailRender.unmount();

    // 3. AdminWaitlistPage
    const waitlistRender = render(
      <MemoryRouter initialEntries={['/admin/waitlist']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/waitlist" element={<AdminWaitlistPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const wlBadge = await screen.findByRole('link', {
      name: /Điểm danh: 3 lần · Vắng mặt: 1\/4 sự kiện/i,
    });
    expect(wlBadge).toHaveAttribute('href', '/admin/users/u-wl');
    expect(screen.getByRole('button', { name: /Chuyển sang chờ duyệt/i })).toBeEnabled();
    expect(waitlistRender.container.querySelector('[style]')).toBeNull();
  });

  it('displays summary.checked_in and per-attendee check-in timestamp & method in AdminEventDetailPage roster', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-roster') {
        return new Response(
          JSON.stringify({
            id: 'ev-roster',
            title: 'HCMC Systems Night',
            description: 'Meetup',
            status: 'completed',
            starts_at: '2026-11-10T12:00:00Z',
            ends_at: '2026-11-10T15:00:00Z',
            timezone: 'Asia/Ho_Chi_Minh',
            location: { type: 'in_person', venue_name: 'Hall B', venue_address: null, online_url: null },
            capacity: 40,
            registered_count: 25,
            seats_remaining: 15,
            registration_closes_at: null,
            cancellation_deadline: null,
            speaker_application_window: { enabled: false, closes_at: null, is_open: false },
            speaker_materials_closes_at: null,
            max_speakers: null,
            approved_speaker_count: 0,
            published_at: '2026-11-01T00:00:00Z',
            cancelled_at: null,
            cancellation_reason: null,
            created_at: '2026-11-01T00:00:00Z',
            updated_at: '2026-11-10T15:10:00Z',
            viewer: null,
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-roster/notification-summary')) {
        return new Response(
          JSON.stringify({
            event_id: 'ev-roster',
            outbox_status: 'sent',
            outbox_attempts: 1,
            fanout_cursor: null,
            fanout_upper_bound: null,
            recipients_created: 10,
            total: 10,
            pending: 0,
            sending: 0,
            sent: 10,
            failed: 0,
            skipped: 0,
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-roster/registrations')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'att-1',
                status: 'registered',
                effective_status: 'event_completed',
                applied_at: '2026-11-02T10:00:00Z',
                registered_at: '2026-11-03T10:00:00Z',
                checked_in_at: '2026-11-10T11:45:00Z',
                check_in_method: 'qr',
                attendee: { id: 'u-1', name: 'Lê Đã Đến', email: 'arrived@example.com' },
                application: { reason: 'Quan tâm chủ đề.', reviewed_by: null, reviewed_at: null, review_note: null },
              },
              {
                id: 'att-2',
                status: 'registered',
                effective_status: 'event_completed',
                applied_at: '2026-11-02T11:00:00Z',
                registered_at: '2026-11-03T11:00:00Z',
                checked_in_at: '2026-11-10T12:05:00Z',
                check_in_method: 'manual',
                attendee: { id: 'u-2', name: 'Phạm Thủ Công', email: 'manual@example.com' },
                application: { reason: 'Trao đổi kỹ thuật.', reviewed_by: null, reviewed_at: null, review_note: null },
              },
              {
                id: 'att-3',
                status: 'registered',
                effective_status: 'event_completed',
                applied_at: '2026-11-02T12:00:00Z',
                registered_at: '2026-11-03T12:00:00Z',
                checked_in_at: null,
                check_in_method: null,
                attendee: { id: 'u-3', name: 'Trần Chưa Đến', email: 'absent@example.com' },
                application: { reason: 'Đăng ký tham dự.', reviewed_by: null, reviewed_at: null, review_note: null },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 3 },
            summary: {
              pending: 0,
              registered: 25,
              checked_in: 19,
              rejected: 1,
              cancelled: 2,
              capacity: 40,
              seats_remaining: 15,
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
      return new Response('{}', { status: 404 });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/events/ev-roster']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Đã check-in: 19 / 25 người đã duyệt')).toBeInTheDocument();

    const table = screen.getByRole('table');
    expect(within(table).getByRole('columnheader', { name: 'Điểm danh' })).toBeInTheDocument();
    // 11:45Z -> 18:45 10/11 in Asia/Ho_Chi_Minh
    expect(within(table).getByText('Đã check-in (18:45 10/11 · QR)')).toBeInTheDocument();
    expect(within(table).getByText('Đã check-in (19:05 10/11 · Thủ công)')).toBeInTheDocument();
    expect(within(table).getByText('Chưa check-in')).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
  });
});
