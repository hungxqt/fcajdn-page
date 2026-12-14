import { formatEventDateTime } from '../../lib/format';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { AdminSubmissionDetailPage } from '../../pages/admin/AdminSubmissionDetailPage';
import { MySubmissionDetailPage } from '../../pages/me/MySubmissionDetailPage';
import { MyEventsPage } from '../../pages/me/MyEventsPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AdminSpeakerSubmissionView, SpeakerSubmissionView } from '../../types/api';

const futureIso = (hoursOffset: number) =>
  new Date(Date.now() + hoursOffset * 3600 * 1000).toISOString();

function makeAdminSub(
  overrides: Partial<AdminSpeakerSubmissionView> = {},
): AdminSpeakerSubmissionView {
  const status = overrides.status ?? 'pending';
  const eventStatus = overrides.event?.status ?? 'published';
  const isEventPublished = eventStatus === 'published';
  const canModerate = isEventPublished && (status === 'pending' || status === 'revision_requested' || status === 'approved');
  return {
    id: 'sub-1',
    event: {
      id: 'ev-1',
      title: 'Rust Systems Summit',
      status: 'published',
      starts_at: futureIso(72),
      ends_at: futureIso(76),
      timezone: 'Asia/Ho_Chi_Minh',
    },
    applicant: {
      id: 'user-speaker',
      name: 'Nguyễn Văn Diễn Giả',
      email: 'speaker@example.com',
      headline: null,
      bio: null,
      github_url: null,
      linkedin_url: null,
      website_url: null,
    },
    topic_title: 'Async Rust Internals',
    topic_description:
      '# Mục tiêu\nTrình bày với **Tokio** và [tài liệu](https://tokio.rs).\n<script>alert(1)</script>',
    speaker_bio: 'Rust developer',
    tags: ['rust', 'tokio'],
    estimated_duration_minutes: 45,
    notes_to_admin: 'Cần micro cài áo',
    status: 'pending',
    effective_status: 'pending',
    reviewed_by: null,
    reviewed_at: null,
    review_note: null,
    private_notes: null,
    approved_by: null,
    approved_at: null,
    approval_note: null,
    reviewed_from_status: null,
    has_checked_in: false,
    review: {
      can_approve: isEventPublished && (status === 'pending' || status === 'revision_requested'),
      can_request_changes: isEventPublished && status === 'pending',
      can_reject: canModerate,
      can_revoke: canModerate,
      approve_blocked_reason: null,
      request_changes_blocked_reason: null,
      reject_blocked_reason: null,
      revoke_blocked_reason: null,
    },
    active_restriction: null,
    file: null,
    session_starts_at: null,
    session_ends_at: null,
    session_room: null,
    display_order: 0,
    speaker_share_slides: false,
    admin_share_slides_approved: false,
    speaker_allow_public_slides: false,
    admin_public_slides_approved: false,
    slides_shared_publicly: false,
    recording_url: null,
    repo_url: null,
    resources_locked_by_admin: false,
    submitted_at: '2026-11-10T09:00:00Z',
    updated_at: '2026-11-10T09:00:00Z',
    ...overrides,
  };
}

function makeOwnerSub(overrides: Partial<SpeakerSubmissionView> = {}): SpeakerSubmissionView {
  return {
    id: 'sub-1',
    participation_id: 'part-spk-1',
    event: {
      id: 'ev-1',
      title: 'Rust Systems Summit',
      status: 'published',
      starts_at: futureIso(72),
      ends_at: futureIso(76),
      timezone: 'Asia/Ho_Chi_Minh',
    },
    topic_title: 'Async Rust Internals',
    topic_description:
      '## Tóm tắt\nNội dung **an toàn** với [Loco](https://loco.rs) và <img src=x onerror=alert(1)>',
    speaker_bio: 'Rust developer',
    tags: ['rust'],
    estimated_duration_minutes: 45,
    notes_to_admin: null,
    status: 'revision_requested',
    effective_status: 'revision_requested',
    review_note: 'Vui lòng bổ sung phần benchmark thực tế.',
    attendee_application_result: null,
    can_edit: true,
    can_manage_files: true,
    file: null,
    session_starts_at: null,
    session_ends_at: null,
    session_room: null,
    display_order: 0,
    speaker_share_slides: false,
    admin_share_slides_approved: false,
    speaker_allow_public_slides: false,
    admin_public_slides_approved: false,
    slides_shared_publicly: false,
    recording_url: null,
    repo_url: null,
    resources_locked_by_admin: false,
    submitted_at: '2026-11-10T09:00:00Z',
    reviewed_at: '2026-11-11T09:00:00Z',
    updated_at: '2026-11-11T09:00:00Z',
    ...overrides,
  };
}

describe('Finding 10 — Speaker Revocation, Revision Request, Resubmit & SafeMarkdown', () => {
  beforeEach(() => {
    clearCsrfToken();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
  });

  it('supports API-99 request-changes on AdminSubmissionDetailPage, reviewing revision_requested, and SafeMarkdown rendering', async () => {
    setCsrfToken('csrf-admin');
    let currentSub = makeAdminSub({ status: 'pending', effective_status: 'pending' });
    const requestBodies: Record<string, unknown>[] = [];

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
      if (url === '/api/v1/events/ev-1') {
        return new Response(
          JSON.stringify({
            id: 'ev-1',
            title: 'Rust Systems Summit',
            description: 'Desc',
            status: 'published',
            starts_at: futureIso(72),
            ends_at: futureIso(76),
            timezone: 'Asia/Ho_Chi_Minh',
            location: { type: 'in_person', venue_name: 'Hall A', venue_address: null, online_url: null },
            capacity: 100,
            registered_count: 10,
            seats_remaining: 90,
            registration_closes_at: null,
            speaker_application_window: { enabled: true, closes_at: null, is_open: true },
            speaker_materials_closes_at: null,
            max_speakers: 5,
            approved_speaker_count: 1,
            published_at: '2026-11-01T00:00:00Z',
            cancelled_at: null,
            cancellation_reason: null,
            created_at: '2026-11-01T00:00:00Z',
            updated_at: '2026-11-01T00:00:00Z',
            viewer: null,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-1' && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify(currentSub), { status: 200 });
      }
      if (
        url === '/api/v1/admin/speaker-submissions/sub-1/request-changes' &&
        init?.method === 'POST'
      ) {
        const body = JSON.parse(String(init.body)) as Record<string, unknown>;
        requestBodies.push(body);
        currentSub = makeAdminSub({
          status: 'revision_requested',
          effective_status: 'revision_requested',
          review_note: String(body.review_note),
          reviewed_by: { id: 'admin-1', name: 'Admin Reviewer' },
          reviewed_at: '2026-11-12T10:00:00Z',
        });
        return new Response(JSON.stringify(currentSub), { status: 200 });
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-1/approve' && init?.method === 'POST') {
        currentSub = makeAdminSub({
          status: 'approved',
          effective_status: 'approved',
          review_note: 'Đã cập nhật đầy đủ.',
          reviewed_by: { id: 'admin-1', name: 'Admin Reviewer' },
          reviewed_at: '2026-11-13T10:00:00Z',
        });
        return new Response(JSON.stringify(currentSub), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-1']}>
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

    expect(await screen.findByText('Async Rust Internals')).toBeInTheDocument();
    const inspector = screen.getByRole('complementary', { name: /^Applicant / });
    expect(within(inspector).getByText(formatEventDateTime(currentSub.submitted_at))).toBeInTheDocument();
    // SafeMarkdown renders heading/link safely and escapes <script>
    expect(screen.getByRole('heading', { level: 3, name: 'Mục tiêu' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'tài liệu' })).toHaveAttribute(
      'href',
      'https://tokio.rs/',
    );
    expect(container.querySelector('script')).toBeNull();
    expect(screen.getByText(/<script>alert\(1\)<\/script>/)).toBeInTheDocument();

    // Validation requires non-empty review_note for request-changes
    fireEvent.click(screen.getByRole('button', { name: /Request changes/i }));
    expect(
      screen.getByText(/Enter the requested changes/i),
    ).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText(/Requested changes/i), {
      target: { value: 'Cần bổ sung sơ đồ kiến trúc và benchmark.' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Request changes/i }));

    await waitFor(() => {
      expect(requestBodies).toEqual([
        { review_note: 'Cần bổ sung sơ đồ kiến trúc và benchmark.' },
      ]);
      expect(screen.getAllByText('Changes requested').length).toBeGreaterThanOrEqual(2);
    });

    // While in revision_requested, Approve and Reject cards remain available to non-author Admin
    expect(screen.queryByRole('button', { name: /Request changes/i })).not.toBeInTheDocument();
    const approveBtn = screen.getByRole('button', { name: /Approve speaker/i });
    expect(approveBtn).toBeEnabled();
    fireEvent.click(approveBtn);

    await waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        '/api/v1/admin/speaker-submissions/sub-1/approve',
        expect.objectContaining({ method: 'POST' }),
      );
    });
    expect(await screen.findByRole('button', { name: /Revoke talk/i })).toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('opens "Revoke talk" modal (API-98) for approved submissions and blocks self-revocation', async () => {
    setCsrfToken('csrf-admin');
    let currentAdminId = 'admin-other';
    let currentSub = makeAdminSub({
      applicant: {
        id: 'admin-self',
        name: 'Speaker Admin',
        email: 'spk@example.com',
        headline: null,
        bio: null,
        github_url: null,
        linkedin_url: null,
        website_url: null,
      },
      status: 'approved',
      effective_status: 'approved',
      reviewed_by: { id: 'admin-third', name: 'Third Admin' },
      reviewed_at: '2026-11-11T08:00:00Z',
    });
    const revokeBodies: Record<string, unknown>[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: currentAdminId,
            email: 'admin@example.com',
            name: 'Admin Actor',
            role: 'admin',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response('{}', { status: 404 });
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-1' && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify(currentSub), { status: 200 });
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-1/revoke' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as Record<string, unknown>;
        revokeBodies.push(body);
        currentSub = makeAdminSub({
          applicant: {
            id: 'admin-self',
            name: 'Speaker Admin',
            email: 'spk@example.com',
            headline: null,
            bio: null,
            github_url: null,
            linkedin_url: null,
            website_url: null,
          },
          status: 'revoked',
          effective_status: 'revoked',
          review_note: String(body.review_note),
          reviewed_by: { id: 'admin-other', name: 'Admin Actor' },
          reviewed_at: '2026-11-12T08:00:00Z',
        });
        return new Response(JSON.stringify(currentSub), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    // 1. Self-submission blocks revoke CTA and directs to /me/submissions/:id
    currentAdminId = 'admin-self';
    const selfView = render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-1']}>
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

    expect(await screen.findByText('Revoke talk')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Revoke talk/i })).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: /your speaker profile/i })).toHaveAttribute(
      'href',
      '/me/submissions/sub-1',
    );
    selfView.unmount();

    // 2. Non-author Admin opens modal and revokes via API-98
    currentAdminId = 'admin-other';
    render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-1']}>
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

    const revokeTrigger = await screen.findByRole('button', { name: /Revoke talk/i });
    fireEvent.click(revokeTrigger);

    const dialog = await screen.findByRole('dialog');
    const confirmBtn = within(dialog).getByRole('button', {
      name: /Revoke participation/i,
    });
    fireEvent.click(confirmBtn);
    expect(within(dialog).getByText(/Enter a revocation reason/i)).toBeInTheDocument();

    fireEvent.change(within(dialog).getByLabelText(/Revocation reason/i), {
      target: { value: 'Diễn giả bận công tác đột xuất.' },
    });
    fireEvent.click(confirmBtn);

    await waitFor(() => {
      expect(revokeBodies).toEqual([{ review_note: 'Diễn giả bận công tác đột xuất.' }]);
      expect(screen.getAllByText('Revoked').length).toBeGreaterThanOrEqual(2);
    });
  });

  it('renders revision_requested alert + edit + API-100 resubmit and revoked alert + ticket link on MySubmissionDetailPage, and the My events entry', async () => {
    setCsrfToken('csrf-speaker');
    let mySub = makeOwnerSub({ status: 'revision_requested', effective_status: 'revision_requested' });
    let resubmitCalls = 0;
    const requestedUrls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'user-speaker',
            email: 'speaker@example.com',
            name: 'Nguyễn Văn Diễn Giả',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response('{}', { status: 404 });
      }
      if (url === '/api/v1/me/speaker-submissions/sub-1' && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify(mySub), { status: 200 });
      }
      if (url === '/api/v1/me/speaker-submissions/sub-1/resubmit' && init?.method === 'POST') {
        resubmitCalls += 1;
        mySub = makeOwnerSub({
          status: 'pending',
          effective_status: 'pending',
          can_edit: true,
        });
        return new Response(JSON.stringify(mySub), { status: 200 });
      }
      if (url.startsWith('/api/v1/me/registrations')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/speaker-submissions')) {
        return new Response(
          JSON.stringify({
            data: [
              makeOwnerSub({
                id: 'sub-revoked',
                participation_id: 'part-spk-revoked',
                topic_title: 'Revoked Talk',
                status: 'revoked',
                effective_status: 'revoked',
                review_note: 'Thay đổi chương trình.',
                can_edit: false,
                can_manage_files: false,
              }),
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    // 1. MySubmissionDetailPage in revision_requested state
    const revView = render(
      <MemoryRouter initialEntries={['/me/submissions/sub-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(
      await screen.findByText('Organizers requested changes'),
    ).toBeInTheDocument();
    expect(screen.getByText('Vui lòng bổ sung phần benchmark thực tế.')).toBeInTheDocument();
    // SafeMarkdown renders heading and strips raw <img>
    expect(screen.getByRole('heading', { level: 3, name: 'Tóm tắt' })).toBeInTheDocument();
    expect(revView.container.querySelector('img')).toBeNull();
    expect(screen.getByRole('button', { name: /Edit proposal/i })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /^Resubmit$/i }));
    await waitFor(() => {
      expect(resubmitCalls).toBe(1);
    });
    expect(await screen.findByText(/Speaker proposal resubmitted for review/i)).toBeInTheDocument();
    revView.unmount();

    // 2. MySubmissionDetailPage in revoked state keeps "View ticket" link visible
    mySub = makeOwnerSub({
      status: 'revoked',
      effective_status: 'revoked',
      review_note: 'Bài trình bày đã được thay thế.',
      can_edit: false,
      can_manage_files: false,
    });
    const revokedView = render(
      <MemoryRouter initialEntries={['/me/submissions/sub-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(
      await screen.findByText('Talk revoked by organizers'),
    ).toBeInTheDocument();
    expect(screen.getByText('Bài trình bày đã được thay thế.')).toBeInTheDocument();
    const ticketLink = screen.getByRole('link', { name: /View ticket/i });
    expect(ticketLink).toHaveAttribute('href', '/me/participations/part-spk-1/ticket');
    revokedView.unmount();

    // 3. My events: the revoked proposal is a speaker entry with a manage link, and its review note stays off the list.
    render(
      <MemoryRouter initialEntries={['/me']}>
        <AuthProvider>
          <Routes>
            <Route path="/me" element={<MyEventsPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Speaker: Revoked')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Manage proposal and slides/i })).toHaveAttribute(
      'href',
      '/me/submissions/sub-revoked',
    );
    expect(screen.queryByText('Thay đổi chương trình.')).not.toBeInTheDocument();
    expect(requestedUrls.some((u) => u.includes('/api/v1/me/speaker-submissions') && u.includes('page=1'))).toBe(true);
  });
});
