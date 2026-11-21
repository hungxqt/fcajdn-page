import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { ApplyToSpeakPage } from '../../pages/me/ApplyToSpeakPage';
import { AdminWaitlistPage } from '../../pages/admin/AdminWaitlistPage';
import { FallbackStatus } from '../submissions/FallbackStatus';
import { clearSession, saveSession } from '../../lib/storage';
import { computeEffectiveRegistrationStatus, registrationStatusLabel } from '../../lib/format';

const futureIso = (hoursOffset: number) =>
  new Date(Date.now() + hoursOffset * 3600 * 1000).toISOString();

const { mockUseAuth } = vi.hoisted(() => ({ mockUseAuth: vi.fn() }));
vi.mock('../../context/AuthContext', () => ({
  useAuth: mockUseAuth,
  useOptionalAuth: mockUseAuth,
}));

const REASON = 'Tôi muốn tham dự để học hỏi kinh nghiệm vận hành Rust thực tế.';
const EMPTY_PAGE = { data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } };

function json(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), { status });
}

function event(overrides: Record<string, unknown> = {}) {
  return {
    id: 'ev-1',
    title: 'Rust & React Workshop',
    description: 'Chi tiết',
    status: 'published',
    starts_at: futureIso(48),
    ends_at: futureIso(52),
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'online', online_url: null },
    capacity: 1,
    registered_count: 1,
    seats_remaining: 0,
    registration_closes_at: null,
    cancellation_deadline: null,
    registration_window: { is_open: true, closes_at: null, waitlist_available: true },
    max_speakers: null,
    approved_speaker_count: 0,
    speaker_application_window: { enabled: true, is_open: true, closes_at: null },
    viewer: { can_manage: false, can_join_waitlist: true, participation: null },
    ...overrides,
  };
}

function registration(status: string, position: number | null) {
  return {
    id: 'reg-w',
    status,
    effective_status: status,
    applied_at: futureIso(0),
    registered_at: null,
    cancelled_at: null,
    can_cancel_until: futureIso(48),
    waitlist_position: position,
    application: {
      reason: REASON,
      source_type: 'direct',
      source_speaker_submission_id: null,
      waitlisted_at: futureIso(0),
      promoted_at: null,
      reviewed_at: null,
      review_note: null,
    },
    event: { id: 'ev-1', title: 'Rust & React Workshop', status: 'published', starts_at: futureIso(48), ends_at: futureIso(52) },
  };
}

function renderEvent() {
  render(
    <MemoryRouter initialEntries={['/events/ev-1']}>
      <Routes>
        <Route path="/events/:eventId" element={<EventDetailPage />} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('v1.7 Waiting List & Attendee Fallback', () => {
  beforeEach(() => {
    saveSession('test-access', 3600);
    mockUseAuth.mockReturnValue({
      user: { id: 'u-user', name: 'Nguyen Van A', email: 'a@example.com', role: 'user' },
      loading: false,
      isAdmin: false,
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearSession();
  });

  it('labels waitlist states and derives waitlist_expired', () => {
    expect(registrationStatusLabel('waitlisted')).toBe('Danh sách chờ');
    expect(registrationStatusLabel('pending')).toBe('Đang chờ duyệt');
    expect(registrationStatusLabel('registered')).toBe('Đã được duyệt tham dự');
    expect(registrationStatusLabel('rejected')).toBe('Đơn tham dự bị từ chối');
    expect(computeEffectiveRegistrationStatus('waitlisted', 'published', futureIso(-1))).toBe(
      'waitlist_expired',
    );
    expect(computeEffectiveRegistrationStatus('waitlisted', 'cancelled', futureIso(5))).toBe(
      'event_cancelled',
    );
  });

  it('joins the waiting list on a full event and explains it does not guarantee admission', async () => {
    const posts: { url: string; body: unknown }[] = [];
    let joined = false;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/events/ev-1/program')) return json(EMPTY_PAGE);
      if (url.startsWith('/api/v1/me/registrations')) return json(EMPTY_PAGE);
      if (url === '/api/v1/events/ev-1/waitlist' && init?.method === 'POST') {
        posts.push({ url, body: JSON.parse(String(init.body)) });
        joined = true;
        return json(registration('waitlisted', 3), 201);
      }
      if (url === '/api/v1/events/ev-1') {
        return json(
          joined
            ? event({
                viewer: {
                  can_manage: false,
                  can_join_waitlist: false,
                  participation: {
                    type: 'attendee',
                    status: 'waitlisted',
                    effective_status: 'waitlisted',
                    registration_id: 'reg-w',
                    submission_id: null,
                    waitlist_position: 3,
                  },
                },
              })
            : event(),
        );
      }
      return json({ error: 'not_found' }, 404);
    });

    renderEvent();
    const join = (await screen.findAllByRole('button', { name: /Tham gia danh sách chờ/i }))[0];
    fireEvent.click(join);
    const reason = await screen.findByLabelText(/Lý do tham gia/i);
    fireEvent.change(reason, { target: { value: REASON } });
    const submit = screen.getByRole('button', { name: /Vào danh sách chờ/i });
    fireEvent.click(submit);

    expect(await screen.findByText(/ở vị trí #3/i)).toBeInTheDocument();
    expect(posts).toEqual([{ url: '/api/v1/events/ev-1/waitlist', body: { reason: REASON } }]);
    expect((await screen.findAllByText(/không đảm bảo bạn được tham dự/i)).length).toBeGreaterThan(0);
    expect((await screen.findAllByText(/vị trí 3 trong danh sách chờ/i)).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('button', { name: /Rời danh sách chờ/i }).length).toBeGreaterThan(0);
  }, 10000);

  it('switches from a direct application to the waiting list on event_full without losing the reason', async () => {
    const posted: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/events/ev-1/program')) return json(EMPTY_PAGE);
      if (url.startsWith('/api/v1/me/registrations')) return json(EMPTY_PAGE);
      if (url === '/api/v1/events/ev-1/registrations' && init?.method === 'POST') {
        posted.push(`apply:${JSON.parse(String(init.body)).reason}`);
        return json(
          { error: 'event_full', description: 'full', errors: { capacity: 1, waitlist_available: true } },
          409,
        );
      }
      if (url === '/api/v1/events/ev-1/waitlist' && init?.method === 'POST') {
        posted.push(`waitlist:${JSON.parse(String(init.body)).reason}`);
        return json(registration('waitlisted', 1), 201);
      }
      if (url === '/api/v1/events/ev-1') {
        // The page still believes a seat is free (stale view).
        return json(
          event({
            seats_remaining: 1,
            registered_count: 0,
            registration_window: { is_open: true, closes_at: null, waitlist_available: false },
            viewer: { can_manage: false, can_join_waitlist: false, participation: null },
          }),
        );
      }
      return json({ error: 'not_found' }, 404);
    });

    renderEvent();
    fireEvent.click((await screen.findAllByRole('button', { name: /^Đăng ký$/i }))[0]);
    const reason = await screen.findByLabelText(/Lý do tham gia/i);
    fireEvent.change(reason, { target: { value: REASON } });
    fireEvent.click(screen.getByRole('button', { name: /Gửi đăng ký/i }));

    expect(await screen.findByText(/vừa hết chỗ hoặc đang có người chờ/i)).toBeInTheDocument();
    expect(screen.getByLabelText(/Lý do tham gia/i)).toHaveValue(REASON);
    fireEvent.click(screen.getByRole('button', { name: /Vào danh sách chờ/i }));
    await waitFor(() => expect(posted).toEqual([`apply:${REASON}`, `waitlist:${REASON}`]));
  });

  it('offers an unchecked attendee fallback on the speaker form and validates its reason', async () => {
    let body: Record<string, unknown> | null = null;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-1') {
        return json(
          event({
            seats_remaining: 5,
            registration_window: { is_open: true, closes_at: null, waitlist_available: false },
          }),
        );
      }
      if (url === '/api/v1/events/ev-1/speaker-submissions' && init?.method === 'POST') {
        body = JSON.parse(String(init.body));
        return json({ id: 'sub-1', participation_id: 'part-sub-1' }, 201);
      }
      return json({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/events/ev-1/apply']}>
        <Routes>
          <Route path="/events/:eventId/apply" element={<ApplyToSpeakPage />} />
          <Route path="/me/submissions/:submissionId" element={<div>submission page</div>} />
        </Routes>
      </MemoryRouter>,
    );

    fireEvent.change(await screen.findByLabelText(/Tiêu đề chủ đề/i), {
      target: { value: 'Rust in production' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Tiếp tục/i }));
    const checkbox = await screen.findByRole('checkbox', { name: /bị từ chối/i });
    expect(checkbox).not.toBeChecked();
    expect(screen.queryByLabelText(/Lý do tham dự dự phòng/i)).not.toBeInTheDocument();

    fireEvent.click(checkbox);
    fireEvent.click(screen.getByRole('button', { name: /Tiếp tục/i }));
    expect(await screen.findByText(/Vui lòng nhập lý do tham gia/i)).toBeInTheDocument();
    expect(body).toBeNull();

    fireEvent.change(screen.getByLabelText(/Lý do tham dự dự phòng/i), {
      target: { value: REASON },
    });
    fireEvent.click(screen.getByRole('button', { name: /Tiếp tục/i }));
    const consent = await screen.findByRole('checkbox', { name: /xác nhận nội dung trên là chính xác/i });
    for (const label of ['Chủ đề', 'Mô tả', 'Thẻ', 'Thời lượng', 'Hồ sơ diễn giả', 'Chia sẻ slide', 'Tham dự dự phòng', 'Ghi chú cho ban tổ chức']) {
      expect(screen.getByText(label)).toBeInTheDocument();
    }
    expect(consent).not.toBeChecked();
    fireEvent.click(screen.getByRole('button', { name: /^Gửi đề xuất$/i }));
    expect(await screen.findByText(/cần xác nhận trước khi gửi/i)).toBeInTheDocument();
    expect(body).toBeNull();
    fireEvent.click(consent);
    fireEvent.click(screen.getByRole('button', { name: /^Gửi đề xuất$/i }));
    expect(await screen.findByText('submission page')).toBeInTheDocument();
    expect(body).toMatchObject({
      topic_title: 'Rust in production',
      attendee_fallback_requested: true,
      attendee_fallback_reason: REASON,
    });
  });

  it('disables a new fallback opt-in when the registration window is closed', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-1') {
        return json(event({ registration_window: { is_open: false, closes_at: futureIso(-1) } }));
      }
      return json({ error: 'not_found' }, 404);
    });
    render(
      <MemoryRouter initialEntries={['/events/ev-1/apply']}>
        <Routes>
          <Route path="/events/:eventId/apply" element={<ApplyToSpeakPage />} />
        </Routes>
      </MemoryRouter>,
    );
    fireEvent.change(await screen.findByLabelText(/Tiêu đề chủ đề/i), { target: { value: 'Rust in production' } });
    fireEvent.click(screen.getByRole('button', { name: /Tiếp tục/i }));
    expect(await screen.findByRole('checkbox', { name: /bị từ chối/i })).toBeDisabled();
    expect(screen.getByText(/Cổng đăng ký tham dự đã đóng/i)).toBeInTheDocument();
  });

  it('reports local draft autosave failures and offers a copy fallback', async () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('Quota exceeded', 'QuotaExceededError');
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-1') return json(event({ seats_remaining: 5 }));
      return json({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/events/ev-1/apply']}>
        <Routes><Route path="/events/:eventId/apply" element={<ApplyToSpeakPage />} /></Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Không thể lưu nháp trên thiết bị này/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Sao chép nháp' })).toBeInTheDocument();
  });

  it('shows the fallback outcome with the not-a-seat notice', () => {
    render(
      <MemoryRouter>
        <FallbackStatus
          audience="owner"
          fallback={{
            requested: false,
            reason: REASON,
            intent_status: 'activated',
            effective_status: 'activated',
            outcome_reason: 'created_waitlisted',
            requested_at: futureIso(-5),
            resolved_at: futureIso(-1),
            activated_registration_id: 'reg-w',
            activated_participation_status: 'waitlisted',
          }}
        />
      </MemoryRouter>,
    );
    expect(screen.getByText('Đang trong danh sách chờ')).toBeInTheDocument();
    expect(screen.getByText(/không đảm bảo bạn được tham dự/i)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Xem đơn tham dự/i })).toHaveAttribute(
      'href',
      '/me/participations',
    );
  });

  it('lets an admin promote the FIFO head and requires a reason for an override', async () => {
    mockUseAuth.mockReturnValue({
      user: { id: 'u-admin', name: 'Admin', email: 'admin@example.com', role: 'admin' },
      loading: false,
      isAdmin: true,
    });
    const item = (id: string, position: number, head: boolean) => ({
      id,
      event_id: 'ev-1',
      event_title: 'Rust & React Workshop',
      event_starts_at: futureIso(48),
      event_status: 'published',
      event_capacity: 1,
      event_registered_count: 1,
      seats_remaining: 0,
      active_pending_count: 0,
      user: { id: `u-${id}`, name: `User ${id}`, email: `${id}@example.com`, status: 'active' },
      status: 'waitlisted',
      effective_status: 'waitlisted',
      reason: REASON,
      source_type: 'direct',
      source_speaker_submission_id: null,
      waitlisted_at: futureIso(-position),
      fifo_position: position,
      is_eligible_for_auto_promote: true,
      can_promote_fifo: head,
      can_promote_with_override: true,
    });
    const calls: { url: string; body: unknown }[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.startsWith('/api/v1/admin/waitlist?')) {
        return json({
          data: [item('w1', 1, true), item('w2', 2, false)],
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
        });
      }
      if (url.includes('/promote') && init?.method === 'POST') {
        calls.push({ url, body: JSON.parse(String(init.body)) });
        return json({ id: 'x', status: 'pending' });
      }
      return json({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/waitlist']}>
        <Routes>
          <Route path="/admin/waitlist" element={<AdminWaitlistPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('User w1', { exact: false })).toBeInTheDocument();
    const promoteButtons = screen.getAllByRole('button', { name: /Chuyển sang chờ duyệt/i });
    expect(promoteButtons[1]).toBeDisabled();
    fireEvent.click(promoteButtons[0]);
    expect(await screen.findByText(/suất chưa được xác nhận/i)).toBeInTheDocument();
    expect(calls[0]).toEqual({ url: '/api/v1/admin/waitlist/w1/promote', body: {} });

    fireEvent.click(screen.getByRole('button', { name: /Ưu tiên ngoại lệ/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Xác nhận ưu tiên/i }));
    expect(await screen.findByText(/Vui lòng nhập lý do ưu tiên ngoại lệ/i)).toBeInTheDocument();
    expect(calls).toHaveLength(1);
    fireEvent.change(screen.getByLabelText(/Lý do ưu tiên ngoại lệ/i), {
      target: { value: 'Khách mời đặc biệt' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Xác nhận ưu tiên/i }));
    await waitFor(() => expect(calls).toHaveLength(2));
    expect(calls[1]).toEqual({
      url: '/api/v1/admin/waitlist/w2/promote',
      body: { override_fifo: true, override_reason: 'Khách mời đặc biệt' },
    });
  });
});
