import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { AdminUserDetailPage } from '../../pages/admin/AdminUserDetailPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AdminUserDetailView, EventView } from '../../types/api';

function makeEvent(): EventView {
  return {
    id: 'ev-roster-1',
    title: 'Hội nghị AI & Rust',
    description: 'Mô tả sự kiện.',
    selection_criteria_note: null,
    status: 'published',
    starts_at: '2027-04-10T02:00:00Z',
    ends_at: '2027-04-10T05:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'Hall B',
      venue_address: '45 Hai Bà Trưng',
      online_url: null,
    },
    capacity: 100,
    registered_count: 10,
    seats_remaining: 90,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: true, closes_at: null, is_open: true },
    speaker_materials_closes_at: null,
    max_speakers: 5,
    approved_speaker_count: 1,
    banner_version: '0',
    banner: null,
    published_at: '2027-01-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    recap_markdown: null,
    recording_url: null,
    series: null,
    topic_tags: [],
    qa_enabled: true,
    qa_require_check_in: false,
    networking_directory_enabled: true,
    intake_questions: [],
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2027-01-01T00:00:00Z',
    viewer: null,
  };
}

function makeDeactivatedUser(): AdminUserDetailView {
  return {
    id: 'usr-deact-1',
    name: 'Trần Minh Đã Đóng',
    email: 'closed@example.com',
    role: 'user',
    status: 'deactivated',
    status_reason: 'Không còn nhu cầu sử dụng tài khoản',
    status_changed_at: '2026-11-17T10:00:00Z',
    deactivated_at: '2026-11-17T10:00:00Z',
    last_login_at: '2026-11-10T08:00:00Z',
    email_verified_at: '2026-01-01T00:00:00Z',
    email_verified: true,
    created_at: '2026-01-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-11-12T09:00:00Z' },
    verification: { status: 'verified', method: 'email_link', verified_at: '2026-01-01T00:00:00Z' },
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
    registration_count: 2,
    speaker_submission_count: 0,
    pending_application_count: 0,
    verification_audit: null,
    attendance_summary: {
      checked_in_attendee_count: 0,
      checked_in_speaker_count: 0,
      tracked_completed_registered_count: 0,
      no_show_count: 0,
      cancelled_after_approval: 0,
      admin_revoked: 0,
      last_checked_in_at: null,
    },
    ownership_audit: {
      id: 'aud-1',
      actor_user_id: 'usr-deact-1',
      method: 'email_link',
      source: 'email_change',
      verified_at: '2026-11-12T09:00:00Z',
      reason: null,
    },
  };
}

function jsonResponse(body: unknown, status = 200) {
  return Promise.resolve(
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

describe('AdminEventDetailPage Roster CSV + Attendees ?q= + AdminUserDetailPage Wave 2 integrations', () => {
  beforeEach(() => {
    setCsrfToken('admin-csrf-token');
  });

  afterEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
  });

  function mockEventDetailFetch(
    csvHandler: (url: string, init?: RequestInit) => Promise<Response>,
    attendeeQueries: string[],
  ) {
    const ev = makeEvent();
    return vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/roster.csv')) {
        return csvHandler(url, init);
      }
      if (url.endsWith(`/api/v1/events/${ev.id}`) || url.endsWith(`/api/v1/admin/events/${ev.id}`)) {
        return jsonResponse(ev);
      }
      if (url.includes('/registrations')) {
        attendeeQueries.push(url);
        return jsonResponse({
          data: [],
          summary: {
            pending: 0,
            registered: 0,
            checked_in: 0,
            rejected: 0,
            cancelled: 0,
            capacity: 100,
            seats_remaining: 100,
          },
          meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
        });
      }
      if (url.includes('/notification-summary')) {
        return jsonResponse({
          event_id: ev.id,
          outbox_status: 'processed',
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
        });
      }
      return jsonResponse({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
      });
    });
  }

  it('downloads roster CSV via downloadApiFile with credentials: "include" (no Authorization header), include param, and Blob URL cleanup', async () => {
    const csvCalls: {
      url: string;
      credentials: RequestCredentials | undefined;
      auth: string | null;
      accept: string | null;
    }[] = [];
    const attendeeQueries: string[] = [];
    mockEventDetailFetch((url, init) => {
      const headers = new Headers(init?.headers);
      csvCalls.push({
        url,
        credentials: init?.credentials,
        auth: headers.get('Authorization'),
        accept: headers.get('Accept'),
      });
      return Promise.resolve(
        new Response('\uFEFFname,email\r\nAn,an@example.com\r\n', {
          status: 200,
          headers: {
            'Content-Type': 'text/csv; charset=utf-8',
            'Content-Disposition': 'attachment; filename="event-ev-roster-1-roster.csv"',
          },
        }),
      );
    }, attendeeQueries);

    const createUrlSpy = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:roster-csv-1');
    const revokeUrlSpy = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    const clickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, 'click')
      .mockImplementation(() => undefined);

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/events/ev-roster-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const exportBtn = await screen.findByRole('button', { name: /Export confirmed roster CSV/i });
    const includeSelect = screen.getByLabelText(/CSV export scope/i) as HTMLSelectElement;
    expect(includeSelect.value).toBe('confirmed');
    expect(container.querySelector('[style]')).toBeNull();

    // Also check Finding 11 audit link on AdminEventDetailPage
    const auditLink = screen.getByRole('link', { name: /View audit log/i });
    expect(auditLink).toHaveAttribute(
      'href',
      '/admin/audit-logs?target_type=event&target_id=ev-roster-1',
    );

    // Click with confirmed
    fireEvent.change(screen.getByLabelText('Status'), { target: { value: 'pending' } });
    fireEvent.click(exportBtn);
    fireEvent.click(exportBtn);
    await waitFor(() => expect(csvCalls).toHaveLength(1));
    expect(csvCalls[0]?.url).toContain('/api/v1/admin/events/ev-roster-1/roster.csv');
    expect([...new URL(csvCalls[0]!.url, 'http://localhost').searchParams]).toEqual([['include', 'confirmed']]);
    expect(csvCalls[0]?.credentials).toBe('include');
    expect(csvCalls[0]?.auth).toBeNull();
    expect(csvCalls[0]?.accept).toContain('text/csv');
    expect(createUrlSpy).toHaveBeenCalledTimes(1);
    expect(clickSpy).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(revokeUrlSpy).toHaveBeenCalledWith('blob:roster-csv-1');
    });

    // Switch to all & export again
    fireEvent.change(includeSelect, { target: { value: 'all' } });
    fireEvent.click(screen.getByRole('button', { name: 'Export all statuses CSV' }));
    await waitFor(() => expect(csvCalls).toHaveLength(2));
    expect([...new URL(csvCalls[1]!.url, 'http://localhost').searchParams]).toEqual([['include', 'all']]);
  });

  it('surfaces JSON error Alert on CSV export failure without creating Blob URL, supports ?q= search and ManualEmailModal', async () => {
    const attendeeQueries: string[] = [];
    const csvResponse = vi.fn()
      .mockResolvedValueOnce(jsonResponse({ error: 'service_unavailable', description: 'Temporary high load.' }, 503))
      .mockResolvedValueOnce(new Response('name,status\nAn,registered\n', {
        headers: { 'Content-Type': 'text/csv' },
      }));
    mockEventDetailFetch(csvResponse, attendeeQueries);
    const createUrlSpy = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:roster-retry');
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-roster-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const exportBtn = await screen.findByRole('button', { name: /Export confirmed roster CSV/i });
    fireEvent.click(exportBtn);

    expect(await screen.findByText(/The service is temporarily unavailable/i)).toBeInTheDocument();
    expect(createUrlSpy).not.toHaveBeenCalled();
    expect(exportBtn).toBeEnabled();
    expect(csvResponse).toHaveBeenCalledTimes(1);

    fireEvent.click(exportBtn);
    await waitFor(() => expect(createUrlSpy).toHaveBeenCalledTimes(1));
    expect(csvResponse).toHaveBeenCalledTimes(2);
    expect(screen.queryByText(/The service is temporarily unavailable/i)).not.toBeInTheDocument();

    // Finding 6: Attendees ?q= search input (min 2 chars via hasMinSearchTermLength)
    const searchInput = screen.getByLabelText(/Search attendees by name or email/i);
    fireEvent.change(searchInput, { target: { value: 'Minh' } });

    await waitFor(
      () => {
        expect(attendeeQueries.some((u) => u.includes('q=Minh'))).toBe(true);
      },
      { timeout: 1500 },
    );

    // Finding 14: Notifications tab -> Send email manually -> ManualEmailModal pre-filled
    fireEvent.click(screen.getByRole('tab', { name: /Email notifications/i }));
    const sendManualBtn = await screen.findByRole('button', { name: /Send email manually/i });
    fireEvent.click(sendManualBtn);

    const dialog = await screen.findByRole('dialog', { name: /Send and test emails manually/i });
    expect(dialog).toHaveTextContent('Hội nghị AI & Rust');
  });

  it('renders deactivated status, email_change audit source, audit link, and ManualEmailModal on AdminUserDetailPage', async () => {
    const targetUser = makeDeactivatedUser();
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith('/api/v1/auth/me')) {
        return jsonResponse({
          id: 'admin-viewer-1',
          name: 'Quản trị viên',
          email: 'admin@example.com',
          role: 'admin',
          status: 'active',
          email_verified: true,
          created_at: '2026-01-01T00:00:00Z',
        });
      }
      if (url.endsWith(`/api/v1/admin/users/${targetUser.id}`)) {
        return jsonResponse(targetUser);
      }
      if (url.includes('/attendance-history')) {
        return jsonResponse({
          data: [],
          meta: { page: 1, page_size: 10, total_items: 0, total_pages: 1 },
        });
      }
      if (url.includes('/settings/email-ownership')) {
        return jsonResponse({
          require_email_ownership_for_password_reset: false,
          require_email_ownership_for_event_emails: false,
          updated_at: null,
        });
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={[`/admin/users/${targetUser.id}`]}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users/:userId" element={<AdminUserDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Deactivated')).toBeInTheDocument();
    expect(screen.getByText('Account was permanently deactivated by its owner')).toBeInTheDocument();
    const accountLog = screen.getByText('Account verification log');
    expect(accountLog.closest('details')).not.toHaveAttribute('open');
    fireEvent.click(accountLog);
    expect(screen.getByText(/Verified email change \(email_change\)/i)).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();

    expect(screen.queryByText('Role & account status')).not.toBeInTheDocument();
    expect(screen.queryByLabelText(`Role for ${targetUser.name}`)).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Suspend account/i })).toBeNull();
    expect(screen.queryByRole('button', { name: /Reactivate account/i })).toBeNull();
    expect(screen.queryByRole('button', { name: /Verify account/i })).toBeNull();

    const auditLink = screen.getByRole('link', { name: /View audit log/i });
    expect(auditLink).toHaveAttribute(
      'href',
      `/admin/audit-logs?target_type=user&target_id=${targetUser.id}`,
    );

    fireEvent.click(screen.getByRole('button', { name: /Send email manually/i }));
    const dialog = await screen.findByRole('dialog', { name: /Send and test emails manually/i });
    expect(dialog).toHaveTextContent('Trần Minh Đã Đóng');
  });
});
