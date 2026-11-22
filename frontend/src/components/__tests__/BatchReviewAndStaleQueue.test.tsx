import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { AdminRegistrationsQueuePage } from '../../pages/admin/AdminRegistrationsQueuePage';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('Batch Attendee Review (API-111) & Stale Pending Controls (Q57/Q60)', () => {
  it('filters >48h stale pending attendees and executes batch approve on AdminEventDetailPage', async () => {
    const requestedUrls: string[] = [];
    let batchApproveDone = false;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = (init?.method ?? 'GET').toUpperCase();
      requestedUrls.push(`${method} ${url}`);

      if (url.includes('/api/v1/events/evt-batch-1') && method === 'GET') {
        return jsonResponse({
          id: 'evt-batch-1',
          title: 'Hội thảo Kiến trúc Hệ thống',
          description: 'Chi tiết sự kiện',
          status: 'published',
          starts_at: '2099-12-01T09:00:00Z',
          ends_at: '2099-12-01T12:00:00Z',
          timezone: 'Asia/Ho_Chi_Minh',
          location: {
            type: 'in_person',
            venue_name: 'Hội trường A',
            venue_address: '1 Đại Cồ Việt',
            online_url: null,
          },
          capacity: 20,
          registered_count: batchApproveDone ? 12 : 10,
          seats_remaining: batchApproveDone ? 8 : 10,
          registration_closes_at: null,
          cancellation_deadline: null,
          speaker_application_window: {
            enabled: false,
            closes_at: null,
            is_open: false,
          },
          speaker_materials_closes_at: null,
          max_speakers: null,
          approved_speaker_count: 0,
          published_at: '2026-10-01T00:00:00Z',
          cancelled_at: null,
          cancellation_reason: null,
          created_at: '2026-10-01T00:00:00Z',
          updated_at: '2026-10-01T00:00:00Z',
          viewer: null,
        });
      }

      if (url.includes('/api/v1/admin/events/evt-batch-1/capacity') && method === 'GET') {
        return jsonResponse({
          event_id: 'evt-batch-1',
          event_status: 'published',
          is_expired: false,
          base_capacity: 20,
          venue_capacity_limit: null,
          effective_venue_limit: 20,
          general_registered_count: batchApproveDone ? 12 : 10,
          general_seats_remaining: batchApproveDone ? 8 : 10,
          eligible_general_pending_count: batchApproveDone ? 0 : 2,
          open_general_review_slots: batchApproveDone ? 8 : 10,
          over_staged_general_pending_count: 0,
          targeted_pending_count: 0,
          allocated_extra_count: 0,
          active_allocated_extra_count: 0,
          consumed_extra_count: 0,
          expired_extra_count: 0,
          released_extra_count: 0,
          active_extra_capacity: 0,
          effective_capacity: 20,
          total_registered_count: batchApproveDone ? 12 : 10,
          eligible_waitlist_count: 0,
          stalled_pending_count: batchApproveDone ? 0 : 2,
          oldest_pending_age_seconds: batchApproveDone ? null : 200000,
          pending_review_threshold_hours: 48,
          auto_promoted_count: 0,
          recent_audits: [],
        });
      }

      if (url.includes('/api/v1/admin/events/evt-batch-1/extra-slots') && method === 'GET') {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 0 },
        });
      }

      if (
        url.includes('/api/v1/admin/events/evt-batch-1/notification-summary') &&
        method === 'GET'
      ) {
        return jsonResponse({
          event_id: 'evt-batch-1',
          queued_count: 0,
          sent_count: 0,
          failed_count: 0,
          recent_deliveries: [],
        });
      }

      if (url.includes('/api/v1/admin/events/evt-batch-1/registrations/batch-review') && method === 'POST') {
        batchApproveDone = true;
        return jsonResponse({
          event_id: 'evt-batch-1',
          decision: 'approve',
          processed_count: 2,
          approved_count: 2,
          rejected_count: 0,
          already_target_count: 0,
          waitlist_promoted_count: 0,
          items: [],
        });
      }

      if (url.includes('/api/v1/admin/events/evt-batch-1/registrations') && method === 'GET') {
        const isPendingFilter = url.includes('status=pending');
        const rows =
          isPendingFilter && !batchApproveDone
            ? [
                {
                  id: 'reg-stale-1',
                  status: 'pending',
                  effective_status: 'pending',
                  capacity_source: 'general',
                  applied_at: '2026-10-01T00:00:00Z',
                  registered_at: null,
                  checked_in_at: null,
                  attendee: {
                    id: 'u-1',
                    name: 'Nguyễn Văn An',
                    email: 'an@example.com',
                    status: 'active',
                  },
                  application: {
                    reason: 'Quan tâm sâu về kiến trúc hệ thống phân tán.',
                    reviewed_by: null,
                    reviewed_at: null,
                    review_note: null,
                  },
                  review: {
                    can_approve: true,
                    can_approve_with_priority_override: false,
                    can_reject: true,
                    approve_blocked_reason: null,
                  },
                },
                {
                  id: 'reg-stale-2',
                  status: 'pending',
                  effective_status: 'pending',
                  capacity_source: 'general',
                  applied_at: '2026-10-01T01:00:00Z',
                  registered_at: null,
                  checked_in_at: null,
                  attendee: {
                    id: 'u-2',
                    name: 'Trần Thị Bình',
                    email: 'binh@example.com',
                    status: 'active',
                  },
                  application: {
                    reason: 'Đang xây dựng dịch vụ Rust tại doanh nghiệp.',
                    reviewed_by: null,
                    reviewed_at: null,
                    review_note: null,
                  },
                  review: {
                    can_approve: true,
                    can_approve_with_priority_override: false,
                    can_reject: true,
                    approve_blocked_reason: null,
                  },
                },
                {
                  id: 'reg-own-admin',
                  status: 'pending',
                  effective_status: 'pending',
                  capacity_source: 'general',
                  applied_at: '2026-10-01T02:00:00Z',
                  registered_at: null,
                  checked_in_at: null,
                  attendee: {
                    id: 'u-admin',
                    name: 'Admin Tự Đăng Ký',
                    email: 'admin@example.com',
                    status: 'active',
                  },
                  application: {
                    reason: 'Đơn của chính mình.',
                    reviewed_by: null,
                    reviewed_at: null,
                    review_note: null,
                  },
                  review: {
                    can_approve: false,
                    can_approve_with_priority_override: false,
                    can_reject: false,
                    approve_blocked_reason: 'own_application',
                  },
                },
              ]
            : [];

        return jsonResponse({
          data: rows,
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: rows.length },
          summary: {
            waitlisted: 0,
            pending: batchApproveDone ? 0 : 3,
            registered: batchApproveDone ? 12 : 10,
            checked_in: 0,
            rejected: 0,
            cancelled: 0,
            capacity: 20,
            seats_remaining: batchApproveDone ? 8 : 10,
            general_registered: batchApproveDone ? 12 : 10,
            stale_pending_count: batchApproveDone ? 0 : 2,
          },
        });
      }

      if (url.includes('/api/v1/admin/speaker-submissions') && method === 'GET') {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 0 },
        });
      }

      return jsonResponse({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/evt-batch-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Pending approval backlog')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Filter > 48h/i }));

    await waitFor(() => {
      expect(
        requestedUrls.some(
          (req) => req.includes('status=pending') && req.includes('stale_hours=48'),
        ),
      ).toBe(true);
    });

    const ownCheckbox = await screen.findByRole('checkbox', {
      name: 'Select application from Admin Tự Đăng Ký',
    });
    expect(ownCheckbox).toBeDisabled();

    fireEvent.click(screen.getByRole('checkbox', { name: 'Select all visible applications' }));

    expect(await screen.findByText(/Approve selected \(2\)/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Approve selected \(2\)/i }));

    expect(await screen.findByText('Batch approve (2 applications)')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Confirm approve \(2\)/i }));

    expect(await screen.findByText(/Batch approved 2\/2 applications/i)).toBeInTheDocument();
  });

  it('guards against mixed-event batch selection and submits single-event batch reject on AdminRegistrationsQueuePage', async () => {
    const requestedUrls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      const method = (init?.method ?? 'GET').toUpperCase();
      requestedUrls.push(`${method} ${url}`);

      if (url.includes('/api/v1/admin/events/evt-alpha/registrations/batch-review') && method === 'POST') {
        return jsonResponse({
          event_id: 'evt-alpha',
          decision: 'reject',
          processed_count: 1,
          approved_count: 0,
          rejected_count: 1,
          already_target_count: 0,
          waitlist_promoted_count: 1,
          items: [],
        });
      }

      if (url.includes('/api/v1/admin/registrations') && method === 'GET') {
        return jsonResponse({
          data: [
            {
              id: 'reg-alpha-1',
              status: 'pending',
              effective_status: 'pending',
              capacity_source: 'general',
              queue_category: 'direct_pending',
              priority_rank: 1,
              ahead_count: 0,
              pending_age_seconds: 200000,
              is_stalled: true,
              applied_at: '2026-10-01T00:00:00Z',
              registered_at: null,
              cancelled_at: null,
              applicant: {
                id: 'u-a1',
                name: 'Lê Minh Tuấn',
                email: 'tuan@example.com',
                status: 'active',
              },
              event: {
                id: 'evt-alpha',
                title: 'Sự kiện Alpha',
                status: 'published',
                starts_at: '2099-12-01T09:00:00Z',
                capacity: 30,
                registered_count: 30,
                seats_remaining: 0,
                general_registered_count: 30,
              },
              application: {
                reason: 'Xin tham dự sự kiện Alpha.',
                reviewed_by: null,
                reviewed_at: null,
                review_note: null,
              },
              review: {
                can_approve: false,
                can_approve_with_priority_override: false,
                can_reject: true,
                approve_blocked_reason: 'event_full',
              },
            },
            {
              id: 'reg-beta-1',
              status: 'pending',
              effective_status: 'pending',
              capacity_source: 'general',
              queue_category: 'direct_pending',
              priority_rank: 1,
              ahead_count: 0,
              pending_age_seconds: 210000,
              is_stalled: true,
              applied_at: '2026-10-01T00:00:00Z',
              registered_at: null,
              cancelled_at: null,
              applicant: {
                id: 'u-b1',
                name: 'Phạm Thu Hà',
                email: 'ha@example.com',
                status: 'active',
              },
              event: {
                id: 'evt-beta',
                title: 'Sự kiện Beta',
                status: 'published',
                starts_at: '2099-12-02T09:00:00Z',
                capacity: 25,
                registered_count: 10,
                seats_remaining: 15,
                general_registered_count: 10,
              },
              application: {
                reason: 'Xin tham dự sự kiện Beta.',
                reviewed_by: null,
                reviewed_at: null,
                review_note: null,
              },
              review: {
                can_approve: true,
                can_approve_with_priority_override: false,
                can_reject: true,
                approve_blocked_reason: null,
              },
            },
          ],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          stale_pending_count: 2,
        });
      }

      return jsonResponse({}, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/registrations']}>
        <Routes>
          <Route path="/admin/registrations" element={<AdminRegistrationsQueuePage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Pending approval backlog')).toBeInTheDocument();

    const staleChip = screen.getByRole('button', { name: /Pending > 48h/i });
    expect(staleChip).toHaveAttribute('aria-pressed', 'false');
    fireEvent.click(staleChip);

    await waitFor(() => {
      expect(requestedUrls.some((req) => req.includes('stale_hours=48'))).toBe(true);
    });
    expect(staleChip).toHaveAttribute('aria-pressed', 'true');

    // Select both rows from different events -> batch buttons must be disabled with explanation
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select application from Lê Minh Tuấn' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select application from Phạm Thu Hà' }));

    expect(
      await screen.findByText(/Selected applications belong to 2 different events/i),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Reject selected \(2\)/i })).toBeDisabled();

    // Unselect Beta event row so only Alpha event is selected
    fireEvent.click(screen.getByRole('checkbox', { name: 'Select application from Phạm Thu Hà' }));

    const rejectBtn = screen.getByRole('button', { name: /Reject selected \(1\)/i });
    expect(rejectBtn).not.toBeDisabled();
    fireEvent.click(rejectBtn);

    expect(await screen.findByText('Batch reject (1 applications)')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/Rejection reason/i), {
      target: { value: 'Exceeded 48-hour confirmation window for pending review.' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Confirm reject \(1\)/i }));

    expect(
      await screen.findByText(
        /Batch rejected 1\/1 applications; auto-promoted 1 from waitlist/i,
      ),
    ).toBeInTheDocument();
  });
});
