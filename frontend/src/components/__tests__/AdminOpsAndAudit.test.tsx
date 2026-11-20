import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { AdminHealthPage } from '../../pages/admin/AdminHealthPage';
import { AdminAuditLogsPage } from '../../pages/admin/AdminAuditLogsPage';
import { clearSession, saveSession } from '../../lib/storage';
import type { AdminOpsHealthView, AdminAuditLogView } from '../../types/api';

function makeHealth(overrides: Partial<AdminOpsHealthView> = {}): AdminOpsHealthView {
  return {
    healthy: true,
    generated_at: '2026-11-17T16:45:00Z',
    breaches: [],
    outbox: {
      pending: 0,
      processing: 0,
      failed: 0,
      oldest_unfinished_age_secs: 0,
      expired_leases_5m: 0,
    },
    email_notifications: {
      pending: 0,
      sending: 0,
      sent_1h: 12,
      failed_1h: 0,
      pending_stale_1h: 0,
      expired_leases_5m: 0,
    },
    queue: {
      queued: 0,
      backlog_5m: 0,
      failed_1h: 0,
      failed_total: 0,
      table_missing: false,
    },
    invariants: {
      registration_counter_drift: 0,
      approved_speaker_count_drift: 0,
      published_without_outbox: 0,
      attendee_without_application: 0,
      attendee_decision_mismatch: 0,
      attendee_self_review: 0,
      active_participation_duplicates: 0,
      waitlisted_with_active_conflict: 0,
      waitlisted_without_application: 0,
      orphan_requested_fallbacks: 0,
      activated_fallback_mismatch: 0,
      waitlist_promotion_stall: 0,
      pending_application_count: 2,
      pending_oldest_age_secs: 180,
    },
    storage_cleanup: {
      submission_files_stale_pending: 0,
      submission_files_unpurged_1h: 0,
      submission_files_unpurged_24h: 0,
      avatars_stale_pending: 0,
      avatars_retired_unpurged_1h: 0,
      avatars_retired_unpurged_24h: 0,
      event_banners_stale_pending: 0,
      event_banners_retired_unpurged_1h: 0,
      event_banners_retired_unpurged_24h: 0,
    },
    ...overrides,
  };
}

function makeAuditLog(overrides: Partial<AdminAuditLogView> = {}): AdminAuditLogView {
  return {
    id: '018f0000-0000-7000-8000-000000000099',
    action: 'waitlist.promoted',
    actor: {
      id: '11111111-1111-4111-8111-111111111111',
      name: 'Quản trị viên A',
    },
    target: {
      type: 'registration',
      id: '22222222-2222-4222-8222-222222222222',
      display_name: 'Nguyễn Văn B — Rust Meetup',
      exists: true,
    },
    metadata: {
      event_pid: '33333333-3333-4333-8333-333333333333',
      applicant_user_id: '44444444-4444-4444-8444-444444444444',
      override_fifo: true,
      promoted_mode: 'admin_override',
      reason: 'Diễn giả khách mời bổ sung',
    },
    created_at: '2026-11-17T16:40:12Z',
    ...overrides,
  };
}

function LocationProbe() {
  const loc = useLocation();
  return <div data-testid="location-search">{loc.search}</div>;
}

describe('Finding 11 — AdminHealthPage, AdminAuditLogsPage, Sidebar & RequireAdmin', () => {
  beforeEach(() => {
    clearSession();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearSession();
  });

  it('adds sidebar links for admins and blocks non-admins on /admin/health and /admin/audit-logs', async () => {
    saveSession('admin-jwt', 3600);
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'admin-1',
            email: 'admin@example.com',
            name: 'Admin User',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/ops/health') {
        return new Response(JSON.stringify(makeHealth()), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/audit-logs')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 25, total_pages: 0, total_items: 0 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const adminView = render(
      <MemoryRouter initialEntries={['/admin/health']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    const sidebar = await screen.findByRole('complementary', { name: /Điều hướng quản trị/i });
    expect(within(sidebar).getByRole('link', { name: /Sức khỏe hệ thống/i })).toHaveAttribute(
      'href',
      '/admin/health',
    );
    expect(within(sidebar).getByRole('link', { name: /Nhật ký quản trị/i })).toHaveAttribute(
      'href',
      '/admin/audit-logs',
    );
    expect(await screen.findByText('Hệ thống hoạt động bình thường')).toBeInTheDocument();
    adminView.unmount();

    // Non-admin blocked on /admin/health and /admin/audit-logs
    saveSession('user-jwt', 3600);
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'user-1',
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

    const blockedHealth = render(
      <MemoryRouter initialEntries={['/admin/health']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText(/Không có quyền truy cập/i)).toBeInTheDocument();
    blockedHealth.unmount();

    render(
      <MemoryRouter initialEntries={['/admin/audit-logs']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText(/Không có quyền truy cập/i)).toBeInTheDocument();
  });

  it('renders healthy, degraded breaches, advisory stall, invariant checkmarks, and race-safe manual refresh on AdminHealthPage', async () => {
    saveSession('admin-jwt', 3600);
    let callCount = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/admin/ops/health') {
        callCount += 1;
        if (callCount === 1) {
          return new Response(JSON.stringify(makeHealth()), { status: 200 });
        }
        return new Response(
          JSON.stringify(
            makeHealth({
              healthy: false,
              generated_at: '2026-11-17T16:50:00Z',
              breaches: ['outbox_failed_gt_0', 'orphan_requested_fallbacks_gt_0'],
              outbox: {
                pending: 2,
                processing: 1,
                failed: 3,
                oldest_unfinished_age_secs: 420,
                expired_leases_5m: 0,
              },
              invariants: {
                ...makeHealth().invariants,
                orphan_requested_fallbacks: 2,
                waitlist_promotion_stall: 1,
              },
            }),
          ),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/health']}>
        <Routes>
          <Route path="/admin/health" element={<AdminHealthPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Hệ thống hoạt động bình thường')).toBeInTheDocument();
    expect(screen.getAllByText('Đạt').length).toBeGreaterThanOrEqual(11);

    fireEvent.click(screen.getByRole('button', { name: /Làm mới/i }));

    expect(
      await screen.findByText(/Hệ thống đang ở trạng thái suy giảm \(2 ngưỡng cảnh báo\)/i),
    ).toBeInTheDocument();
    expect(screen.getByText('Outbox có bản ghi thất bại')).toBeInTheDocument();
    expect(screen.getByText('Dự phòng tham dự bị treo (orphan fallback)')).toBeInTheDocument();
    expect(screen.getByText('Lệch: 2')).toBeInTheDocument();
    expect(
      screen.getByText(/Cảnh báo tham khảo: 1 sự kiện có tồn đọng chuyển danh sách chờ/i),
    ).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('renders AdminAuditLogsPage with URL-synced filters, override_fifo badge, live target links, and deleted draft text', async () => {
    saveSession('admin-jwt', 3600);
    const requestedUrls: string[] = [];

    const logs: AdminAuditLogView[] = [
      makeAuditLog(),
      makeAuditLog({
        id: '018f0000-0000-7000-8000-000000000100',
        action: 'event.draft_deleted',
        actor: {
          id: '11111111-1111-4111-8111-111111111111',
          name: 'Quản trị viên A',
        },
        target: {
          type: 'event',
          id: '55555555-5555-4555-8555-555555555555',
          display_name: 'Sự kiện nháp đã xóa',
          exists: false,
        },
        metadata: { title: 'Sự kiện nháp đã xóa' },
        created_at: '2026-11-17T15:00:00Z',
      }),
    ];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      if (url.startsWith('/api/v1/admin/audit-logs')) {
        return new Response(
          JSON.stringify({
            data: logs,
            meta: { page: 1, page_size: 25, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/audit-logs']}>
        <Routes>
          <Route
            path="/admin/audit-logs"
            element={
              <>
                <LocationProbe />
                <AdminAuditLogsPage />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Nguyễn Văn B — Rust Meetup')).toBeInTheDocument();
    expect(screen.getByText('Bỏ qua FIFO')).toBeInTheDocument();

    // Live registration target is linked
    const liveLink = screen.getByRole('link', { name: 'Nguyễn Văn B — Rust Meetup' });
    expect(liveLink).toHaveAttribute(
      'href',
      '/admin/registrations/22222222-2222-4222-8222-222222222222',
    );

    // Deleted draft event target is plain text (not linked) with badge
    expect(screen.queryByRole('link', { name: 'Sự kiện nháp đã xóa' })).toBeNull();
    expect(screen.getAllByText('Sự kiện nháp đã xóa').length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText('Bản nháp đã xóa')).toBeInTheDocument();

    // Sync filters with URL
    fireEvent.change(screen.getByLabelText('Lọc hành động'), {
      target: { value: 'waitlist.promoted' },
    });
    fireEvent.change(screen.getByLabelText('Lọc loại đối tượng'), {
      target: { value: 'registration' },
    });
    fireEvent.change(screen.getByLabelText('Lọc mã quản trị viên'), {
      target: { value: '11111111-1111-4111-8111-111111111111' },
    });
    fireEvent.change(screen.getByLabelText('Lọc mã đối tượng'), {
      target: { value: '22222222-2222-4222-8222-222222222222' },
    });
    fireEvent.change(screen.getByLabelText('Từ thời điểm'), {
      target: { value: '2026-11-17T08:00' },
    });
    fireEvent.change(screen.getByLabelText('Đến thời điểm'), {
      target: { value: '2026-11-17T18:00' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Áp dụng bộ lọc/i }));

    await waitFor(() => {
      const last = requestedUrls[requestedUrls.length - 1];
      expect(last).toContain('action=waitlist.promoted');
      expect(last).toContain('target_type=registration');
      expect(last).toContain('actor_id=11111111-1111-4111-8111-111111111111');
      expect(last).toContain('target_id=22222222-2222-4222-8222-222222222222');
      expect(last).toContain('from=');
      expect(last).toContain('to=');
    });

    const locSearch = screen.getByTestId('location-search').textContent || '';
    expect(locSearch).toContain('action=waitlist.promoted');
    expect(locSearch).toContain('target_type=registration');

    // Clear filters
    fireEvent.click(screen.getByRole('button', { name: /Xóa bộ lọc/i }));
    await waitFor(() => {
      expect(screen.getByTestId('location-search').textContent).toBe('');
    });
    expect(container.querySelector('[style]')).toBeNull();
  });
});
