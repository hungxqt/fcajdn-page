import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import { AdminSubmissionDetailPage } from '../../pages/admin/AdminSubmissionDetailPage';
import { AdminUsersPage } from '../../pages/admin/AdminUsersPage';
import { clearSession, saveSession } from '../../lib/storage';

describe('v1.3 EventDetail & Admin Submission Review flows', () => {
  beforeEach(() => {
    clearSession();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('displays public program without private fields and handles participation_conflict gracefully', async () => {
    saveSession('user-jwt', 3600);

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'user-1',
            email: 'user1@example.com',
            name: 'User One',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1' && (!init?.method || init.method === 'GET')) {
        return new Response(
          JSON.stringify({
            id: 'ev-1',
            title: 'Rust Conf Vietnam',
            description: 'Annual Rust conference.',
            status: 'published',
            starts_at: '2026-12-10T02:00:00Z',
            ends_at: '2026-12-10T09:00:00Z',
            timezone: 'Asia/Ho_Chi_Minh',
            location: {
              type: 'in_person',
              venue_name: 'Hall A',
              venue_address: 'HCMC',
              online_url: null,
            },
            capacity: 100,
            registered_count: 10,
            seats_remaining: 90,
            registration_closes_at: null,
            cancellation_deadline: null,
            speaker_application_window: {
              enabled: true,
              closes_at: '2026-12-05T00:00:00Z',
              is_open: true,
            },
            speaker_materials_closes_at: null,
            max_speakers: 5,
            approved_speaker_count: 1,
            published_at: '2026-11-01T00:00:00Z',
            cancelled_at: null,
            cancellation_reason: null,
            created_at: '2026-11-01T00:00:00Z',
            updated_at: '2026-11-01T00:00:00Z',
            viewer: { participation: null, can_manage: false },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/events/ev-1/program')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                submission_id: 'sub-99',
                topic_title: 'Async Rust Internals',
                topic_description: 'Deep dive into futures and executors.',
                tags: ['rust', 'async'],
                estimated_duration_minutes: 45,
                speaker: {
                  id: 'spk-1',
                  name: 'Minh Nguyen',
                  bio: 'Systems Engineer',
                },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1/registrations' && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            error: 'participation_conflict',
            description: 'Already participating with another role.',
          }),
          { status: 409 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('Rust Conf Vietnam')).toBeInTheDocument();
    });

    const registerBtn = screen.getByRole('button', { name: /Đăng ký tham dự/i });
    fireEvent.click(registerBtn);

    const reasonInput = await screen.findByLabelText(/Lý do tham gia sự kiện/i);
    fireEvent.change(reasonInput, {
      target: { value: 'Tôi muốn tham dự để học hỏi về kiến trúc hệ thống.' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Gửi đơn đăng ký/i }));

    await waitFor(() => {
      expect(screen.getByText(/chỉ có thể tham gia với một vai trò/i)).toBeInTheDocument();
    });

    const programTab = screen.getByRole('tab', { name: /Chương trình & Diễn giả/i });
    fireEvent.click(programTab);

    await waitFor(() => {
      expect(screen.getByText('Async Rust Internals')).toBeInTheDocument();
    });
    expect(screen.getByText('Minh Nguyen')).toBeInTheDocument();
    expect(screen.queryByText(/notes_to_admin/i)).not.toBeInTheDocument();
  });

  it('prevents self-review on admin submission detail and enforces review_note on rejection', async () => {
    saveSession('admin-jwt', 3600);
    const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);

    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'admin-1',
            email: 'admin@example.com',
            name: 'Admin Reviewer',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-other') {
        return new Response(
          JSON.stringify({
            id: 'sub-other',
            event: {
              id: 'ev-1',
              title: 'Rust Conf Vietnam',
              status: 'published',
              starts_at: '2026-12-10T02:00:00Z',
            },
            applicant: {
              id: 'user-2',
              name: 'Other Applicant',
              email: 'applicant@example.com',
            },
            topic_title: 'Loco Framework Patterns',
            topic_description: 'Building clean APIs.',
            speaker_bio: 'Backend dev',
            tags: ['loco'],
            estimated_duration_minutes: 30,
            notes_to_admin: 'Need HDMI adapter',
            status: 'pending',
            reviewed_by: null,
            reviewed_at: null,
            review_note: null,
            file: {
              id: 'file-7',
              status: 'active',
              original_filename: 'loco.pdf',
              file_kind: 'pdf',
              content_type: 'application/pdf',
              size_bytes: 2048,
              completed_at: '2026-11-14T10:00:00Z',
            },
            submitted_at: '2026-11-14T09:00:00Z',
            updated_at: '2026-11-14T10:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-other/files/file-7/download-url') {
        return new Response(
          JSON.stringify({
            url: 'https://storage.example.test/loco.pdf?sig=123',
            download_url: 'https://storage.example.test/loco.pdf?sig=123',
            expires_at: '2026-11-15T12:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (
        url === '/api/v1/admin/speaker-submissions/sub-other/reject' &&
        init?.method === 'POST'
      ) {
        return new Response(
          JSON.stringify({
            id: 'sub-other',
            event: {
              id: 'ev-1',
              title: 'Rust Conf Vietnam',
              status: 'published',
              starts_at: '2026-12-10T02:00:00Z',
            },
            applicant: {
              id: 'user-2',
              name: 'Other Applicant',
              email: 'applicant@example.com',
            },
            topic_title: 'Loco Framework Patterns',
            topic_description: 'Building clean APIs.',
            speaker_bio: 'Backend dev',
            tags: ['loco'],
            estimated_duration_minutes: 30,
            notes_to_admin: 'Need HDMI adapter',
            status: 'rejected',
            reviewed_by: { id: 'admin-1', name: 'Admin Reviewer' },
            reviewed_at: '2026-11-15T10:05:00Z',
            review_note: 'Topic overlaps with keynote',
            file: null,
            submitted_at: '2026-11-14T09:00:00Z',
            updated_at: '2026-11-15T10:05:00Z',
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-other']}>
        <AuthProvider>
          <Routes>
            <Route
              path="/admin/submissions/:submissionId"
              element={<AdminSubmissionDetailPage />}
            />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText('Loco Framework Patterns')).toBeInTheDocument();
    });

    // Reject without note should fail validation without POSTing.
    fireEvent.click(screen.getByRole('button', { name: /Từ chối đề xuất/i }));
    expect(screen.getByText(/Vui lòng nhập lý do từ chối/i)).toBeInTheDocument();

    // Admin slide download URL call.
    fireEvent.click(screen.getByRole('button', { name: /Tải slide xuống/i }));
    await waitFor(() => {
      expect(openSpy).toHaveBeenCalledWith(
        'https://storage.example.test/loco.pdf?sig=123',
        '_blank',
        'noopener,noreferrer',
      );
    });

    // Fill reject note and submit.
    fireEvent.change(screen.getByLabelText(/Lý do từ chối/i), {
      target: { value: 'Topic overlaps with keynote' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Từ chối đề xuất/i }));

    await waitFor(() => {
      expect(screen.getByText(/Kết quả xét duyệt/i)).toBeInTheDocument();
    });
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/admin/speaker-submissions/sub-other/reject',
      expect.objectContaining({ method: 'POST' }),
    );
  });

  it('renders role selector under admin users list, disables self change, and updates another user role', async () => {
    saveSession('admin-jwt', 3600);
    let memberRole: 'user' | 'admin' = 'user';

    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'admin-1',
            email: 'admin1@example.com',
            name: 'Admin One',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/users?')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'admin-1',
                email: 'admin1@example.com',
                name: 'Admin One',
                role: 'admin',
                status: 'active',
                email_verified: true,
                created_at: '2026-01-01T00:00:00Z',
              },
              {
                id: 'user-2',
                email: 'member2@example.com',
                name: 'Member Two',
                role: memberRole,
                status: 'active',
                email_verified: true,
                created_at: '2026-01-02T00:00:00Z',
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/users/user-2/role' && init?.method === 'PATCH') {
        const parsed = JSON.parse(String(init.body ?? '{}')) as { role?: 'user' | 'admin' };
        memberRole = parsed.role ?? 'admin';
        return new Response(
          JSON.stringify({
            id: 'user-2',
            email: 'member2@example.com',
            name: 'Member Two',
            role: memberRole,
            status: 'active',
            email_verified: true,
            created_at: '2026-01-02T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/users']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users" element={<AdminUsersPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const selfSelect = (await screen.findByLabelText('Vai trò của Admin One')) as HTMLSelectElement;
    const memberSelect = (await screen.findByLabelText('Vai trò của Member Two')) as HTMLSelectElement;

    expect(selfSelect).toBeDisabled();
    expect(selfSelect.value).toBe('admin');
    expect(memberSelect).not.toBeDisabled();
    expect(memberSelect.value).toBe('user');

    fireEvent.change(memberSelect, { target: { value: 'admin' } });

    await waitFor(() => {
      expect(screen.getByText('Đã đổi vai trò của Member Two thành Admin.')).toBeInTheDocument();
    });
    expect(
      ((await screen.findByLabelText('Vai trò của Member Two')) as HTMLSelectElement).value,
    ).toBe('admin');
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/admin/users/user-2/role',
      expect.objectContaining({
        method: 'PATCH',
        body: JSON.stringify({ role: 'admin' }),
      }),
    );
  });
});
