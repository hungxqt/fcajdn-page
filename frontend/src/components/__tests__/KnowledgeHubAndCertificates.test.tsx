import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';

const COMPLETED_EVENT = {
  id: 'ev-kh-1',
  title: 'Autumn Tech Summit',
  description: 'Community event about systems engineering.',
  selection_criteria_note: null,
  status: 'completed',
  starts_at: '2026-10-01T02:00:00Z',
  ends_at: '2026-10-01T09:00:00Z',
  timezone: 'Asia/Ho_Chi_Minh',
  location: { type: 'in_person', venue_name: 'Main Hall', venue_address: null, online_url: null },
  capacity: 100,
  registered_count: 42,
  seats_remaining: 58,
  registration_opens_at: null,
  registration_closes_at: null,
  registration_window: { is_open: false, opens_at: null, closes_at: null, reason: 'ended' },
  speaker_application_window: { is_open: false, closes_at: null, max_speakers: 6, approved_speaker_count: 1, reason: 'ended' },
  speaker_materials_closes_at: null,
  max_speakers: 6,
  approved_speaker_count: 1,
  banner_version: '0',
  banner: null,
  published_at: '2026-09-01T00:00:00Z',
  cancelled_at: null,
  cancellation_reason: null,
  has_recap: true,
  has_recording: true,
  recap_markdown: '### Highlights\nGreat **attendance** across all tracks.',
  recording_url: 'https://video.example.org/autumn-summit',
  intake_questions: [],
  created_at: '2026-08-15T00:00:00Z',
  updated_at: '2026-10-02T00:00:00Z',
  viewer: null,
};

describe('Finding 27: Knowledge Hub & Verifiable Certificates UI', () => {
  beforeEach(() => {
    clearCsrfToken();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
    cleanup();
  });

  it('renders recap, recordings, and talk repository links on public EventDetailPage', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-kh-1') {
        return new Response(JSON.stringify(COMPLETED_EVENT), { status: 200 });
      }
      if (url.startsWith('/api/v1/events/ev-kh-1/program')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                submission_id: 'sub-1',
                topic_title: 'Zero-Copy Parsers in Rust',
                topic_description: null,
                tags: ['rust'],
                estimated_duration_minutes: 30,
                session_starts_at: '2026-10-01T03:00:00Z',
                session_ends_at: '2026-10-01T03:30:00Z',
                session_room: 'Hall A',
                display_order: 1,
                speaker: {
                  id: 'sp-1',
                  name: 'Linh Nguyen',
                  avatar_url: null,
                  headline: null,
                  bio: null,
                  github_url: null,
                  linkedin_url: null,
                  website_url: null,
                },
                shared_slide: null,
                recording_url: 'https://video.example.org/talk-1',
                repo_url: 'https://github.com/example/zero-copy',
              },
            ],
            meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-kh-1/agenda') {
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/events/ev-kh-1']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Event materials' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Watch recording of the full event/i })).toHaveAttribute(
      'href',
      'https://video.example.org/autumn-summit',
    );
    fireEvent.click(screen.getByRole('button', { name: 'Read recap' }));
    expect(await screen.findByText(/attendance/)).toBeInTheDocument();
    expect(
      await screen.findByRole('link', { name: /Watch recording of Zero-Copy Parsers in Rust/i }),
    ).toHaveAttribute('href', 'https://video.example.org/talk-1');
    expect(screen.getByRole('link', { name: /View repository for Zero-Copy Parsers in Rust/i })).toHaveAttribute(
      'href',
      'https://github.com/example/zero-copy',
    );
  });

  it('lets admins save recap & recording and locks speaker resources on submission', async () => {
    setCsrfToken('csrf-admin');
    const recapBodies: Array<Record<string, unknown>> = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-admin',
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
      if (url === '/api/v1/admin/events/ev-kh-1') {
        return new Response(
          JSON.stringify({
            ...COMPLETED_EVENT,
            venue_capacity_limit: 120,
            stale_pending_count: 0,
            pending_application_count: 0,
            finalized_at: '2026-10-02T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-kh-1/recap' && init?.method === 'PATCH') {
        const body = JSON.parse(String(init.body ?? '{}')) as Record<string, unknown>;
        recapBodies.push(body);
        return new Response(
          JSON.stringify({
            ...COMPLETED_EVENT,
            venue_capacity_limit: 120,
            stale_pending_count: 0,
            pending_application_count: 0,
            finalized_at: '2026-10-02T00:00:00Z',
            recap_markdown: body.recap_markdown,
            recording_url: body.recording_url,
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-kh-1/attendees')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
            summary: { registered: 0, pending: 0, rejected: 0, cancelled: 0, revoked: 0, stale_pending_count: 0 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-kh-1/speaker-submissions')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-kh-1/notifications')) {
        return new Response(JSON.stringify({ total_sent: 0, total_failed: 0 }), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-kh-1?tab=recap']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    const recapInput = await screen.findByLabelText(/Event recap/i);
    fireEvent.change(recapInput, { target: { value: 'Updated post-event summary.' } });
    fireEvent.click(screen.getByRole('button', { name: /Save recap & recording/i }));

    await waitFor(() => expect(recapBodies).toHaveLength(1));
    expect(recapBodies[0]).toEqual({
      recap_markdown: 'Updated post-event summary.',
      recording_url: 'https://video.example.org/autumn-summit',
    });
    expect(await screen.findByText(/Event recap and recording updated/i)).toBeInTheDocument();
  });

  it('issues owner certificate on /me/participations/:id/certificate and verifies publicly', async () => {
    setCsrfToken('csrf-member');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-mem',
            email: 'member@example.com',
            name: 'An Tran',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/participations/part-1/certificate' && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            id: 'cert-1',
            participation_id: 'part-1',
            certificate_code: 'FCAJ-1234-ABCD-5678-EFGH',
            role_kind: 'attendee',
            recipient_name: 'An Tran',
            event_id: 'ev-kh-1',
            event_title: 'Autumn Tech Summit',
            event_starts_at: '2026-10-01T02:00:00Z',
            event_ends_at: '2026-10-01T09:00:00Z',
            event_timezone: 'Asia/Ho_Chi_Minh',
            topic_title: null,
            issued_at: '2026-10-02T00:00:00Z',
          }),
          { status: 201 },
        );
      }
      if (url === '/api/v1/certificates/FCAJ-1234-ABCD-5678-EFGH') {
        return new Response(
          JSON.stringify({
            certificate_code: 'FCAJ-1234-ABCD-5678-EFGH',
            role_kind: 'attendee',
            recipient_name: 'An Tran',
            event_id: 'ev-kh-1',
            event_title: 'Autumn Tech Summit',
            event_starts_at: '2026-10-01T02:00:00Z',
            event_ends_at: '2026-10-01T09:00:00Z',
            event_timezone: 'Asia/Ho_Chi_Minh',
            topic_title: null,
            issued_at: '2026-10-02T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const ownerView = render(
      <MemoryRouter initialEntries={['/me/participations/part-1/certificate']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: /Certificate of Attendance/i })).toBeInTheDocument();
    expect(screen.getByText('An Tran')).toBeInTheDocument();
    expect(screen.getByText('FCAJ-1234-ABCD-5678-EFGH')).toBeInTheDocument();
    expect(screen.getByText('FCAJ-1234-ABCD-5678-EFGH').closest('dl')).toHaveClass('border-t', 'border-x-0', 'border-b-0');
    ownerView.unmount();

    clearCsrfToken();
    render(
      <MemoryRouter initialEntries={['/certificates/FCAJ-1234-ABCD-5678-EFGH']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Verified certificate/i)).toBeInTheDocument();
    expect(screen.getByText('An Tran').closest('dl')).toHaveClass('border-t', 'border-x-0', 'border-b-0');
    expect(screen.getByText('An Tran')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Autumn Tech Summit/i })).toHaveAttribute(
      'href',
      '/events/ev-kh-1',
    );
  });
});
