import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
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

function makeEvent(status: EventStatus = 'published', overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-ann-1',
    title: 'Vietnam Rust Forum',
    description: 'Chi tiết sự kiện **Rust**.',
    selection_criteria_note: null,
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
    registration_opens_at: null,
    registration_closes_at: '2027-05-09T17:00:00Z',
    registration_window: {
      opens_at: null,
      is_open: status === 'published',
      closes_at: '2027-05-09T17:00:00Z',
    },
    speaker_application_window: { enabled: true, closes_at: null, is_open: true },
    speaker_materials_closes_at: null,
    max_speakers: 6,
    approved_speaker_count: 2,
    banner_version: '0',
    banner: null,
    published_at: status === 'draft' ? null : '2027-04-01T00:00:00Z',
    cancelled_at: status === 'cancelled' ? '2027-04-15T00:00:00Z' : null,
    cancellation_reason: status === 'cancelled' ? 'Bảo trì hội trường' : null,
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
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
  });

  it('validates compose inputs after interaction, confirms via modal, shows SafeMarkdown & delivery stats, and handles 429 cooldown', async () => {
    setCsrfToken('csrf-admin');
    const items: AdminAnnouncementView[] = [makeAdminAnnouncement()];
    let postCall = 0;
    const historyQueries: string[] = [];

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
        historyQueries.push(url);
        const page = Number(new URL(url, 'https://example.test').searchParams.get('page'));
        return jsonResponse({
          data: page === 1 ? items : [makeAdminAnnouncement({ subject: 'Second page announcement' })],
          meta: { page, page_size: 10, total_items: 30, total_pages: 3 },
        });
      }
      return jsonResponse({}, 404);
    });

    const { container } = render(
      <MemoryRouter>
        <AdminEventAnnouncementsSection event={makeEvent('published')} />
      </MemoryRouter>,
    );

    // History is available before the composer is opened.
    const firstSubject = await screen.findByText('Mở cổng check-in từ 08:00');
    const pagers = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(pagers).toHaveLength(2);
    const [top, bottom] = pagers;
    expect(top.compareDocumentPosition(firstSubject) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(firstSubject.compareDocumentPosition(bottom) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const focusTarget = screen.getByRole('group', { name: 'Top pagination, page 1 of 3' });
    const scrollIntoView = vi.fn();
    Object.defineProperty(focusTarget, 'scrollIntoView', { value: scrollIntoView });
    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    expect(focusTarget).not.toHaveFocus();
    expect(scrollIntoView).not.toHaveBeenCalled();
    expect(await screen.findByText('Second page announcement')).toBeInTheDocument();
    expect(screen.getAllByRole('navigation', { name: 'Pagination' }).map((pager) => pager.textContent))
      .toEqual([expect.stringContaining('Page 2 of 3'), expect.stringContaining('Page 2 of 3')]);
    expect(focusTarget).toHaveAccessibleName('Top pagination, page 2 of 3');
    expect(focusTarget).toHaveFocus();
    expect(scrollIntoView).toHaveBeenCalledWith({ block: 'start' });
    fireEvent.click(within(top).getByRole('button', { name: 'Previous' }));
    await screen.findByText('Mở cổng check-in từ 08:00');
    expect(historyQueries[0]).toContain('page_size=10');
    const delivery = screen.getByText('Total: 42').parentElement;
    expect(delivery).toHaveClass('border-t', 'border-x-0', 'border-b-0');
    expect(delivery?.closest('details')).not.toHaveAttribute('open');
    const newAnnouncement = screen.getByRole('button', { name: 'New announcement' });
    expect(newAnnouncement).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('textbox', { name: /Subject/ })).toBeNull();
    fireEvent.click(newAnnouncement);
    expect(newAnnouncement).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText(/Event links are not added automatically/)).toBeInTheDocument();
    expect(screen.getByText('(44)')).toBeInTheDocument();
    expect(screen.getByText('(42)')).toBeInTheDocument();
    expect(screen.getByText('(2)')).toBeInTheDocument();
    const logLink = screen.getByRole('link', { name: /Email delivery logs/i });
    expect(logLink).toHaveAttribute(
      'href',
      '/admin/notifications?event_id=ev-ann-1&notification_type=event_announcement&status=all',
    );
    expect(container.querySelector('script')).toBeNull();
    expect(
      container.querySelector('[style]:not([data-slot="checkbox"] *):not(input[aria-hidden="true"][type="checkbox"])'),
    ).toBeNull();
    expect(screen.getByText('Total: 42')).toBeInTheDocument();
    expect(screen.getByText('Sent: 37')).toBeInTheDocument();

    // No premature validation error on initial render
    expect(screen.queryByText(/Subject must be between 3 and 160 characters\./)).toBeNull();

    // Submitting empty form validates and focuses subject input
    fireEvent.click(screen.getByRole('button', { name: /Review & send announcement/i }));
    const subjectInput = screen.getByLabelText(/Subject/i);
    expect(
      await screen.findByText(/Subject must be between 3 and 160 characters\./),
    ).toBeInTheDocument();
    expect(document.activeElement).toBe(subjectInput);

    // Fill valid form with radio option + markdown + uncheck email
    fireEvent.click(screen.getByLabelText(/Confirmed attendees only/i));
    fireEvent.change(subjectInput, { target: { value: 'Cập nhật phòng họp' } });
    fireEvent.click(screen.getByRole('button', { name: 'Hide composer' }));
    expect(screen.queryByRole('textbox', { name: /Subject/ })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'New announcement' }));
    expect(screen.getByRole('textbox', { name: /Subject/ })).toHaveValue('Cập nhật phòng họp');
    fireEvent.change(screen.getByRole('textbox', { name: /Message body/i }), {
      target: { value: 'Phòng họp chuyển sang **Tầng 3 - Sảnh A**.' },
    });
    fireEvent.click(screen.getByRole('checkbox'));

    // Opens confirmation modal first with live count; confirm executes POST
    fireEvent.click(screen.getByRole('button', { name: /Review & send announcement/i }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/42/)).toBeInTheDocument();
    expect(within(dialog).queryByText(/currently has 0 recipients/i)).toBeNull();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Publish announcement' }));

    expect(
      await screen.findByText('Announcement published in the event feed (in-app only).'),
    ).toBeInTheDocument();
    expect(await screen.findByText('Cập nhật phòng họp')).toBeInTheDocument();
    expect(screen.getByText('In-app only (no email sent)')).toBeInTheDocument();

    // 2nd publish triggers 429 cooldown countdown alert + disables submit button
    fireEvent.change(screen.getByRole('textbox', { name: /Subject/ }), { target: { value: 'Thông báo kế tiếp' } });
    fireEvent.change(screen.getByRole('textbox', { name: /Message body/i }), {
      target: { value: 'Nội dung gửi quá nhanh để kiểm tra cooldown.' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Review & send announcement/i }));
    const dialog2 = await screen.findByRole('dialog');
    fireEvent.click(within(dialog2).getByRole('button', { name: 'Publish announcement' }));

    expect(
      await screen.findByText(/An announcement was recently sent for this event\. Wait 120 seconds before sending another\./i),
    ).toBeInTheDocument();
    const waitBtn = screen.getByRole('button', { name: /Wait 120s/i });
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
    fireEvent.click(screen.getByRole('button', { name: 'New announcement' }));
    fireEvent.change(screen.getByRole('textbox', { name: /Subject/ }), {
      target: { value: 'Thông báo chưa có người nhận' },
    });
    fireEvent.change(screen.getByRole('textbox', { name: /Message body/i }), {
      target: { value: 'Nội dung kiểm tra thông báo khi chưa có người tham gia.' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Review & send announcement/i }));
    const zeroDialog = await screen.findByRole('dialog');
    expect(within(zeroDialog).getByText(/currently has 0 recipients/i)).toBeInTheDocument();
  });

  it('keeps the composer collapsed and available for a completed event', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(() => jsonResponse({
      data: [],
      meta: { page: 1, page_size: 10, total_pages: 0, total_items: 0 },
    }));
    render(
      <MemoryRouter>
        <AdminEventAnnouncementsSection event={makeEvent('completed')} />
      </MemoryRouter>,
    );
    await screen.findByRole('heading', { name: 'Sent announcements' });
    expect(screen.queryByRole('textbox', { name: /Subject/ })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'New announcement' }));
    expect(screen.getByRole('textbox', { name: /Subject/ })).toBeEnabled();
  });

  it('hides compose form on draft/cancelled events and integrates cleanly inside AdminEventDetailPage notifications tab', async () => {
    setCsrfToken('csrf-admin');
    const ev = makeEvent('cancelled');

    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith(`/api/v1/admin/events/${ev.id}`) || url.endsWith(`/api/v1/events/${ev.id}`)) {
        return jsonResponse({
          ...ev,
          venue_capacity_limit: ev.capacity,
          stale_pending_count: 0,
          pending_application_count: 0,
          finalized_at: null,
        });
      }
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

    fireEvent.click(await screen.findByRole('tab', { name: /Email log/i }));
    expect(await screen.findByText('Event announcements')).toBeInTheDocument();
    expect(
      screen.getByText(/Announcements cannot be published for a canceled event\./i),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Review & send announcement/i })).toBeNull();
    expect(screen.getByText('Mở cổng check-in từ 08:00')).toBeInTheDocument();
  });

  it('shows scoped announcements on EventDetailPage (including ?tab=announcements deep link) and hides for ineligible users', async () => {
    setCsrfToken('csrf-user');
    let viewerParticipation: NonNullable<EventView['viewer']>['participation'] = {
      type: 'attendee',
      status: 'registered',
      effective_status: 'registered',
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
              attendee_participation: viewerParticipation,
              speaker_participation: null,
              co_speaker_participation: null,
              self_service_restricted: false,
              restriction: null,
              can_manage: false,
              staff_role: null,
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

    // 1. Deep link ?tab=announcements focuses announcements view with back link to overview
    const { container } = render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-ann-1?tab=announcements']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );

    expect(
      await screen.findByRole('heading', { name: /Event announcements \(1\)/i }),
    ).toBeInTheDocument();
    expect(await screen.findByText('Hướng dẫn gửi xe & check-in')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Overview' })).toHaveAttribute(
      'href',
      '/events/ev-ann-1',
    );
    expect(container.querySelector('script')).toBeNull();
    expect(
      container.querySelector('[style]:not([data-slot="checkbox"] *):not(input[aria-hidden="true"][type="checkbox"])'),
    ).toBeNull();

    // Overview route also displays the announcements section for confirmed attendees
    cleanup();
    render(
      <AuthProvider>
        <MemoryRouter initialEntries={['/events/ev-ann-1']}>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </MemoryRouter>
      </AuthProvider>,
    );
    expect(await screen.findByText('About this event')).toBeInTheDocument();
    expect(await screen.findByText('Hướng dẫn gửi xe & check-in')).toBeInTheDocument();

    // 2. Pending user does not see announcements even with ?tab=announcements
    cleanup();
    viewerParticipation = {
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

    await screen.findByText('About this event');
    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: /Event announcements/i })).toBeNull();
    });
  });
});
