import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearSession, saveSession } from '../../lib/storage';
import { AdminEventAnnouncementsSection } from '../announcements/AdminEventAnnouncementsSection';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import type {
  AdminAnnouncementView,
  EventStatus,
  EventView,
  ParticipantAnnouncementView,
  UserView,
} from '../../types/api';

function jsonResponse(body: unknown, status = 200, headers?: Record<string, string>) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json', ...headers },
    }),
  );
}

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'user-1',
    email: 'participant@example.com',
    name: 'Nguyễn Minh',
    role: 'user',
    status: 'active',
    email_verified: true,
    created_at: '2026-11-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-01T00:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-11-01T00:00:00Z' },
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
    ...overrides,
  };
}

function makeEvent(status: EventStatus = 'published', overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-ann-1',
    title: 'Vietnam Rust Forum',
    description: 'Chi tiết sự kiện **Rust**.',
    status,
    starts_at: '2027-05-10T02:00:00Z',
    ends_at: '2027-05-10T09:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'hybrid',
      venue_name: 'Hội trường B1',
      venue_address: 'Hà Nội',
      online_url: null,
    },
    capacity: 120,
    registered_count: 42,
    seats_remaining: 78,
    registration_closes_at: '2027-05-09T17:00:00Z',
    registration_window: {
      is_open: status === 'published',
      closes_at: '2027-05-09T17:00:00Z',
      waitlist_available: false,
    },
    cancellation_deadline: '2027-05-09T17:00:00Z',
    speaker_application_window: { enabled: true, closes_at: null, is_open: true },
    speaker_materials_closes_at: null,
    max_speakers: 6,
    approved_speaker_count: 2,
    banner_version: '0',
    banner: null,
    published_at: status === 'draft' ? null : '2027-04-01T00:00:00Z',
    cancelled_at: status === 'cancelled' ? '2027-04-15T00:00:00Z' : null,
    cancellation_reason: status === 'cancelled' ? 'Bảo trì hội trường' : null,
    created_at: '2027-03-01T00:00:00Z',
    updated_at: '2027-04-01T00:00:00Z',
    viewer: null,
    ...overrides,
  };
}

function makeAdminAnnouncement(
  overrides: Partial<AdminAnnouncementView> = {},
): AdminAnnouncementView {
  return {
    id: 'ann-1',
    event_id: 'ev-ann-1',
    audience: 'all_confirmed',
    subject: 'Mở cổng check-in từ 08:00',
    body_markdown: 'Vui lòng chuẩn bị **mã QR vé** <script>alert(1)</script> trước khi vào cửa.',
    email_dispatched: true,
    author: { id: 'adm-1', name: 'Trần Quản Trị' },
    delivery: {
      total: 42,
      pending: 2,
      sending: 1,
      sent: 37,
      failed: 1,
      skipped: 1,
    },
    created_at: '2027-05-01T07:00:00Z',
    ...overrides,
  };
}

function makeParticipantAnnouncement(
  overrides: Partial<ParticipantAnnouncementView> = {},
): ParticipantAnnouncementView {
  return {
    id: 'ann-p1',
    event_id: 'ev-ann-1',
    audience: 'confirmed_attendees',
    subject: 'Hướng dẫn gửi xe & check-in',
    body_markdown: 'Gửi xe tại **tầng hầm B2** <script>evil()</script>.',
    author_name: 'Ban tổ chức Rust VN',
    created_at: '2027-05-02T03:00:00Z',
    ...overrides,
  };
}

describe('Finding 15 — Organizer Event Announcements & Participant Broadcasts', () => {
  beforeEach(() => {
    clearSession();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearSession();
  });

  it('validates compose inputs after interaction, confirms via modal, shows SafeMarkdown & delivery stats, and handles 429 cooldown', async () => {
    saveSession('admin-jwt', 3600);
    const items: AdminAnnouncementView[] = [makeAdminAnnouncement()];
    let postCall = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/api/v1/admin/events/ev-ann-1/announcements')) {
        if (init?.method === 'POST') {
          postCall += 1;
          if (postCall === 1) {
            const payload = JSON.parse(String(init.body)) as Record<string, unknown>;
            expect(payload.audience).toBe('confirmed_attendees');
            expect(payload.send_email).toBe(false);
            const created = makeAdminAnnouncement({
              id: 'ann-2',
              audience: 'confirmed_attendees',
              subject: String(payload.subject),
              body_markdown: String(payload.body_markdown),
              email_dispatched: false,
              delivery: null,
            });
            items.unshift(created);
            return jsonResponse(created, 201);
          }
          return jsonResponse(
            {
              error: 'announcement_rate_limited',
              description: 'Rate limited',
              errors: {
                reason: 'cooldown',
                limit: 3,
                window_seconds: 300,
                retry_after_seconds: 120,
              },
            },
            429,
            { 'Retry-After': '120' },
          );
        }
        return jsonResponse({
          data: items,
          meta: { page: 1, page_size: 10, total_items: items.length, total_pages: 1 },
        });
      }
      return jsonResponse({}, 404);
    });

    const { container } = render(
      <MemoryRouter>
        <AdminEventAnnouncementsSection event={makeEvent('published')} />
      </MemoryRouter>,
    );

    // Security warning, audience live counts, quick link, and history card
    expect(await screen.findByText('Mở cổng check-in từ 08:00')).toBeInTheDocument();
    expect(screen.getByText(/Lưu ý bảo mật liên kết trực tuyến/i)).toBeInTheDocument();
    expect(screen.getByText('(44 người)')).toBeInTheDocument();
    expect(screen.getByText('(42 người)')).toBeInTheDocument();
    expect(screen.getByText('(2 người)')).toBeInTheDocument();
    const logLink = screen.getByRole('link', { name: /Nhật ký gửi email/i });
    expect(logLink).toHaveAttribute(
      'href',
      '/admin/notifications?event_id=ev-ann-1&notification_type=event_announcement&status=all',
    );
    expect(container.querySelector('script')).toBeNull();
    expect(container.querySelector('[style]')).toBeNull();
    expect(screen.getByText('Tổng: 42')).toBeInTheDocument();
    expect(screen.getByText('Đã gửi: 37')).toBeInTheDocument();

    // No premature validation error on initial render
    expect(screen.queryByText(/Tiêu đề phải có từ 3 đến 160 ký tự/)).toBeNull();

    // Submitting empty form validates and focuses subject input
    fireEvent.click(screen.getByRole('button', { name: /Gửi thông báo/i }));
    const subjectInput = screen.getByLabelText(/Tiêu đề thông báo/i);
    expect(await screen.findByText(/Tiêu đề phải có từ 3 đến 160 ký tự/)).toBeInTheDocument();
    expect(document.activeElement).toBe(subjectInput);

    // Fill valid form with radio option + markdown + uncheck email
    fireEvent.click(screen.getByLabelText(/Chỉ người tham dự đã xác nhận/i));
    fireEvent.change(subjectInput, { target: { value: 'Cập nhật phòng họp' } });
    fireEvent.change(screen.getByRole('textbox', { name: /Nội dung thông báo/i }), {
      target: { value: 'Phòng họp chuyển sang **Tầng 3 - Sảnh A**.' },
    });
    fireEvent.click(screen.getByRole('checkbox'));

    // Opens confirmation modal first with live count; confirm executes POST
    fireEvent.click(screen.getByRole('button', { name: /Gửi thông báo/i }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/42/)).toBeInTheDocument();
    expect(within(dialog).queryByText(/Nhóm nhận hiện có 0 người/i)).toBeNull();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Xác nhận gửi thông báo' }));

    expect(
      await screen.findByText('Đã đăng thông báo sự kiện trong ứng dụng (không gửi email).'),
    ).toBeInTheDocument();
    expect(await screen.findByText('Cập nhật phòng họp')).toBeInTheDocument();
    expect(screen.getByText('Chỉ hiển thị trong ứng dụng (không phát email)')).toBeInTheDocument();

    // 2nd publish triggers 429 cooldown countdown alert + disables submit button
    fireEvent.change(subjectInput, { target: { value: 'Thông báo kế tiếp' } });
    fireEvent.change(screen.getByRole('textbox', { name: /Nội dung thông báo/i }), {
      target: { value: 'Nội dung gửi quá nhanh để kiểm tra cooldown.' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Gửi thông báo/i }));
    const dialog2 = await screen.findByRole('dialog');
    fireEvent.click(within(dialog2).getByRole('button', { name: 'Xác nhận gửi thông báo' }));

    expect(
      await screen.findByText(/Bạn vừa gửi thông báo cho sự kiện này\. Vui lòng chờ 120 giây/i),
    ).toBeInTheDocument();
    const waitBtn = screen.getByRole('button', { name: /Chờ 120s/i });
    expect(waitBtn).toBeDisabled();

    // 0-recipient event shows explicit zero-count note inside confirmation modal
    cleanup();
    render(
      <MemoryRouter>
        <AdminEventAnnouncementsSection
          event={makeEvent('published', { registered_count: 0, approved_speaker_count: 0 })}
        />
      </MemoryRouter>,
    );
    expect(await screen.findByText('Mở cổng check-in từ 08:00')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/Tiêu đề thông báo/i), {
      target: { value: 'Thông báo chưa có người nhận' },
    });
    fireEvent.change(screen.getByRole('textbox', { name: /Nội dung thông báo/i }), {
      target: { value: 'Nội dung kiểm tra thông báo khi chưa có người tham gia.' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Gửi thông báo/i }));
    const zeroDialog = await screen.findByRole('dialog');
    expect(within(zeroDialog).getByText(/Nhóm nhận hiện có 0 người/i)).toBeInTheDocument();
  });

  it('hides compose form on draft/cancelled events and integrates cleanly inside AdminEventDetailPage notifications tab', async () => {
    saveSession('admin-jwt', 3600);
    const ev = makeEvent('cancelled');

    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith(`/api/v1/events/${ev.id}`)) return jsonResponse(ev);
      if (url.includes('/notification-summary')) return jsonResponse({ error: 'not_found' }, 404);
      if (url.includes(`/api/v1/admin/events/${ev.id}/announcements`)) {
        return jsonResponse({
          data: [makeAdminAnnouncement()],
          meta: { page: 1, page_size: 10, total_items: 1, total_pages: 1 },
        });
      }
      return jsonResponse({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 0 },
      });
    });

    render(
      <MemoryRouter initialEntries={[`/admin/events/${ev.id}`]}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    fireEvent.click(await screen.findByRole('tab', { name: /Thông báo email/i }));
    expect(await screen.findByText('Thông báo tới người tham gia sự kiện')).toBeInTheDocument();
    expect(
      screen.getByText(/Sự kiện đã bị hủy nên không thể phát hành thông báo mới/i),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Gửi thông báo/i })).toBeNull();
    expect(screen.getByText('Mở cổng check-in từ 08:00')).toBeInTheDocument();
  });

  it('shows scoped announcements tab & overview preview on EventDetailPage for confirmed participants and hides for ineligible users', async () => {
    saveSession('user-jwt', 3600);
    let viewerParticipation: NonNullable<EventView['viewer']>['participation'] = {
      type: 'attendee',
      status: 'registered',
      effective_status: 'registered',
      registration_id: 'reg-1',
      submission_id: null,
      waitlist_position: null,
    };

    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return jsonResponse(makeUser());
      }
      if (url === '/api/v1/events/ev-ann-1') {
        return jsonResponse(
          makeEvent('published', {
            viewer: {
              participation: viewerParticipation,
              can_manage: false,
              can_join_waitlist: false,
            },
          }),
        );
      }
      if (url.startsWith('/api/v1/events/ev-ann-1/announcements')) {
        return jsonResponse({
          data: [makeParticipantAnnouncement()],
          meta: { page: 1, page_size: 10, total_items: 1, total_pages: 1 },
        });
      }
      if (url.startsWith('/api/v1/events/ev-ann-1/program')) {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 20, total_items: 0, total_pages: 0 },
        });
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 1, total_items: 0, total_pages: 0 },
        });
      }
      return jsonResponse({}, 404);
    });

    // 1. Deep link ?tab=announcements opens tab directly for confirmed attendee
    const { container } = render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-ann-1?tab=announcements']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    const annTab = await screen.findByRole('tab', { name: /Thông báo \(1\)/i });
    expect(annTab).toHaveAttribute('aria-selected', 'true');
    expect(await screen.findByText('Hướng dẫn gửi xe & check-in')).toBeInTheDocument();
    expect(container.querySelector('script')).toBeNull();
    expect(container.querySelector('[style]')).toBeNull();

    // Overview tab shows latest announcement preview card
    fireEvent.click(screen.getByRole('tab', { name: 'Tổng quan sự kiện' }));
    expect(await screen.findByText('Thông báo mới nhất từ ban tổ chức')).toBeInTheDocument();

    // 2. Pending user does not see announcements tab even with ?tab=announcements
    cleanup();
    viewerParticipation = {
      type: 'attendee',
      status: 'pending',
      effective_status: 'pending',
      registration_id: 'reg-1',
      submission_id: null,
      waitlist_position: null,
    };

    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-ann-1?tab=announcements']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    await screen.findByRole('tab', { name: 'Tổng quan sự kiện' });
    await waitFor(() => {
      expect(screen.queryByRole('tab', { name: /Thông báo/i })).toBeNull();
    });
  });
});
