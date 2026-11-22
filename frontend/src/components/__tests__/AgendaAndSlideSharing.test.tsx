import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { ProgramTab } from '../events/ProgramTab';
import { SubmissionForm } from '../submissions/SubmissionForm';
import { MySubmissionDetailPage } from '../../pages/me/MySubmissionDetailPage';
import { AdminSubmissionDetailPage } from '../../pages/admin/AdminSubmissionDetailPage';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { clearSession, saveSession } from '../../lib/storage';
import type { PublicProgramItemView } from '../../types/api';

describe('Feature 2: Event Agenda & Opt-In Slide Sharing', () => {
  beforeEach(() => {
    clearSession();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearSession();
  });

  it('formats Feature 2 domain and contextual errors in English', () => {
    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'session_schedule_out_of_bounds',
          description: 'Out of bounds',
          errors: { out_of_bounds_count: 2 },
        }),
      ),
    ).toMatch(/2 approved sessions/);

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'submission_not_approved', description: '' }),
      ),
    ).toMatch(/approved/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'submission_not_eligible_for_sharing',
          description: '',
        }),
      ),
    ).toMatch(/slide sharing/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({ status: 409, code: 'slide_file_required', description: '' }),
      ),
    ).toMatch(/slide/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'slides_not_available',
          description: '',
          errors: { reason: 'event_not_started' },
        }),
      ),
    ).toMatch(/after the event starts/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'slides_not_available',
          description: '',
          errors: { reason: 'event_cancelled' },
        }),
      ),
    ).toMatch(/canceled/i);

    expect(
      getFriendlyErrorMessage(
        new ApiError({
          status: 409,
          code: 'slides_not_available',
          description: '',
          errors: { reason: 'not_shared' },
        }),
      ),
    ).toMatch(/shared/i);
  });

  it('renders Asia/Ho_Chi_Minh timeline, multi-day dates, room badges, unscheduled fallback, and gated API-75 slide downloads', async () => {
    saveSession('attendee-token', 3600);
    const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);

    let resolveDownload!: (res: Response) => void;
    let downloadCalls = 0;
    let shouldFailDownload = false;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/events/ev-1/program/sub-1/slides/download-url') {
        downloadCalls += 1;
        if (shouldFailDownload) {
          return Promise.resolve(
            new Response(
              JSON.stringify({
                error: 'slides_not_available',
                description: 'Not started',
                errors: { reason: 'event_not_started' },
              }),
              { status: 409 },
            ),
          );
        }
        return new Promise<Response>((resolve) => {
          resolveDownload = resolve;
        });
      }
      return Promise.resolve(new Response('{}', { status: 404 }));
    });

    const items: PublicProgramItemView[] = [
      {
        submission_id: 'sub-1',
        topic_title: 'Zero-Downtime Migrations in PostgreSQL 17',
        topic_description: 'NOT VALID constraints and lock timeouts.',
        tags: ['postgresql'],
        estimated_duration_minutes: 45,
        // 02:00Z -> 09:00 Asia/Ho_Chi_Minh
        session_starts_at: '2026-12-20T02:00:00Z',
        session_ends_at: '2026-12-20T02:45:00Z',
        session_room: 'Hội trường A',
        display_order: 10,
        speaker: {
          id: 'spk-1',
          name: 'Nguyễn An',
          headline: null,
          bio: 'DBA',
          avatar_url: null,
          github_url: null,
          linkedin_url: null,
          website_url: null,
          has_portfolio: false,
        },
        shared_slide: {
          original_filename: 'pg17.pdf',
          file_kind: 'pdf',
          size_bytes: 2_458_112,
          can_download: true,
        },
      },
      {
        submission_id: 'sub-2',
        topic_title: 'Async Rust Production Patterns',
        topic_description: null,
        tags: [],
        estimated_duration_minutes: 30,
        session_starts_at: '2026-12-21T03:00:00Z',
        session_ends_at: '2026-12-21T03:30:00Z',
        session_room: 'Phòng B',
        display_order: 20,
        speaker: {
          id: 'spk-2',
          name: 'Trần Bình',
          headline: null,
          bio: null,
          avatar_url: null,
          github_url: null,
          linkedin_url: null,
          website_url: null,
          has_portfolio: false,
        },
        shared_slide: {
          original_filename: 'async.pptx',
          file_kind: 'pptx',
          size_bytes: 1_048_576,
          can_download: false,
        },
      },
      {
        submission_id: 'sub-3',
        topic_title: 'Lightning Talk Q&A',
        topic_description: null,
        tags: [],
        estimated_duration_minutes: 15,
        session_starts_at: null,
        session_ends_at: null,
        session_room: null,
        display_order: 0,
        speaker: {
          id: 'spk-3',
          name: 'Lê Chi',
          headline: null,
          bio: null,
          avatar_url: null,
          github_url: null,
          linkedin_url: null,
          website_url: null,
          has_portfolio: false,
        },
        shared_slide: null,
      },
    ];

    const { container } = render(
      <ProgramTab
        eventId="ev-1"
        eventStartsAt="2026-12-20T01:00:00Z"
        eventEndsAt="2026-12-21T10:00:00Z"
        program={{
          data: items,
          meta: { page: 1, page_size: 20, total_pages: 1, total_items: 3 },
        }}
        loading={false}
        error={null}
        onPageChange={vi.fn()}
      />,
    );

    // Multi-day event renders en-US Vietnam dates and 12-hour times without raw IANA zone labels
    expect(container.textContent).toContain('12/20/2026, 09:00 AM – 09:45 AM');
    expect(container.textContent).toContain('12/21/2026, 10:00 AM – 10:30 AM');
    expect(screen.getByText('Hội trường A')).toBeInTheDocument();
    expect(screen.getByText('Phòng B')).toBeInTheDocument();
    expect(screen.getAllByText('Time not scheduled').length).toBeGreaterThan(0);
    expect(container.textContent).not.toMatch(/Asia\/|UTC|GMT/);

    // can_download === false shows confirmed-attendee informational badge, no broken download button
    expect(
      screen.getByText('Presentation materials are available to confirmed attendees'),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /PPTX/i })).not.toBeInTheDocument();

    // can_download === true renders accessible download button with synchronous double-click guard
    const downloadBtn = screen.getByRole('button', { name: /Download materials \(PDF · 2\.34 MB\)/i });
    fireEvent.click(downloadBtn);
    fireEvent.click(downloadBtn);
    expect(downloadCalls).toBe(1);
    expect(downloadBtn).toHaveAttribute('aria-disabled', 'true');
    expect(downloadBtn).not.toBeDisabled();

    resolveDownload(
      new Response(
        JSON.stringify({
          url: 'https://storage.example.test/slides/pg17.pdf?sig=1',
          download_url: 'https://storage.example.test/slides/pg17.pdf?sig=1',
          expires_at: '2026-12-20T03:05:00Z',
        }),
        { status: 200 },
      ),
    );

    await waitFor(() => {
      expect(openSpy).toHaveBeenCalledWith(
        'https://storage.example.test/slides/pg17.pdf?sig=1',
        '_blank',
        'noopener,noreferrer',
      );
    });

    // Inline error alert when API-75 fails
    shouldFailDownload = true;
    const retryBtn = await screen.findByRole('button', { name: /Download materials \(PDF · 2\.34 MB\)/i });
    fireEvent.click(retryBtn);
    expect(await screen.findByText(/after the event starts/i)).toBeInTheDocument();

    expect(container.querySelector('[style]')).toBeNull();
  });

  it('defaults speaker_share_slides to false in SubmissionForm and toggles API-74 with dual-gate status on MySubmissionDetailPage', async () => {
    const submittedPayloads: unknown[] = [];
    const formRender = render(
      <SubmissionForm
        submitLabel="Submit proposal"
        submitting={false}
        formError={null}
        fieldErrors={{}}
        onSubmit={(payload) => {
          submittedPayloads.push(payload);
        }}
      />,
    );

    const shareCheckbox = screen.getByRole('checkbox', {
      name: /Share slides with confirmed attendees after the event starts\. Admin file approval is required\./i,
    });
    expect(shareCheckbox).not.toBeChecked();

    fireEvent.change(screen.getByLabelText(/Topic title/i), {
      target: { value: 'PostgreSQL Indexing Deep Dive' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Submit proposal' }));
    expect(submittedPayloads[0]).toMatchObject({
      topic_title: 'PostgreSQL Indexing Deep Dive',
      speaker_share_slides: false,
    });

    fireEvent.click(shareCheckbox);
    expect(shareCheckbox).toBeChecked();
    fireEvent.click(screen.getByRole('button', { name: 'Submit proposal' }));
    expect(submittedPayloads[1]).toMatchObject({
      speaker_share_slides: true,
    });
    expect(formRender.container.querySelector('[style]')).toBeNull();
    formRender.unmount();

    // Owner detail page: schedule display + API-74 toggle + dual-gate status + replacement reset notice
    saveSession('speaker-token', 3600);
    let speakerOptIn = false;
    const patchCalls: unknown[] = [];

    const buildSub = () => ({
      id: 'sub-own-1',
      participation_id: 'part-own-1',
      event: {
        id: 'ev-1',
        title: 'Vietnam Systems Conf',
        status: 'published',
        starts_at: '2026-12-20T01:00:00Z',
      },
      topic_title: 'PostgreSQL Indexing Deep Dive',
      topic_description: 'B-tree and GIN internals.',
      speaker_bio: 'Principal Engineer',
      tags: ['postgres'],
      estimated_duration_minutes: 45,
      notes_to_admin: null,
      status: 'approved',
      effective_status: 'approved',
      review_note: null,
      can_edit: false,
      can_manage_files: true,
      file: {
        id: 'f-1',
        status: 'active',
        original_filename: 'indexing.pdf',
        file_kind: 'pdf',
        content_type: 'application/pdf',
        size_bytes: 512_000,
        completed_at: '2026-12-10T10:00:00Z',
      },
      session_starts_at: '2026-12-20T02:00:00Z',
      session_ends_at: '2026-12-20T02:45:00Z',
      session_room: 'Hội trường A',
      display_order: 5,
      speaker_share_slides: speakerOptIn,
      admin_share_slides_approved: true,
      slides_shared_publicly: speakerOptIn,
      submitted_at: '2026-12-01T10:00:00Z',
      reviewed_at: '2026-12-05T10:00:00Z',
      updated_at: '2026-12-10T10:00:00Z',
    });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-speaker',
            email: 'speaker@example.com',
            name: 'Speaker One',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/speaker-submissions/sub-own-1' && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify(buildSub()), { status: 200 });
      }
      if (
        url === '/api/v1/me/speaker-submissions/sub-own-1/slide-sharing' &&
        init?.method === 'PATCH'
      ) {
        const body = JSON.parse(String(init.body)) as { speaker_share_slides: boolean };
        patchCalls.push(body);
        speakerOptIn = body.speaker_share_slides;
        return new Response(JSON.stringify(buildSub()), { status: 200 });
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response('{}', { status: 404 });
      }
      return new Response('{}', { status: 404 });
    });

    const detailRender = render(
      <MemoryRouter initialEntries={['/me/submissions/sub-own-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/me/submissions/:submissionId" element={<MySubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Share slides with attendees')).toBeInTheDocument();
    expect(detailRender.container.textContent).toContain('12/20/2026, 09:00 AM – 09:45 AM');
    expect(screen.getByText('Hội trường A')).toBeInTheDocument();
    expect(screen.getByText(/Speaker approval/i)).toBeInTheDocument();
    expect(screen.getByText(/^Admin file approval$/i)).toBeInTheDocument();
    expect(screen.getByText(/automatically resets admin file approval/i)).toBeInTheDocument();

    const enableBtn = screen.getByRole('button', { name: /Turn on slide sharing/i });
    fireEvent.click(enableBtn);

    await waitFor(() => {
      expect(patchCalls).toEqual([{ speaker_share_slides: true }]);
    });
    expect(await screen.findByRole('button', { name: /Turn off slide sharing/i })).toBeInTheDocument();
    expect(detailRender.container.querySelector('[style]')).toBeNull();
  });

  it('manages session schedule & slide approval via API-73 on AdminSubmissionDetailPage (blocking self-approval & missing file) and shows chips on AdminEventDetailPage', async () => {
    saveSession('admin-token', 3600);

    let currentAdminId = 'admin-self';
    let hasFile = false;
    let adminApprovedSlides = false;
    let sessionStartsAt: string | null = null;
    let sessionEndsAt: string | null = null;
    let sessionRoom: string | null = null;
    let displayOrder = 0;
    const schedulePatches: Record<string, unknown>[] = [];

    const buildAdminSub = () => ({
      id: 'sub-adm-1',
      event: {
        id: 'ev-1',
        title: 'Vietnam Systems Conf',
        status: 'published',
        starts_at: '2026-12-20T01:00:00Z',
      },
      applicant: {
        id: 'admin-self',
        name: 'Speaker Applicant',
        email: 'applicant@example.com',
      },
      topic_title: 'Lock-Free Queues in Rust',
      topic_description: 'Atomics and memory ordering.',
      speaker_bio: 'Systems Engineer',
      tags: ['rust'],
      estimated_duration_minutes: 40,
      notes_to_admin: null,
      status: 'approved',
      effective_status: 'approved',
      reviewed_by: { id: 'admin-other', name: 'Other Admin' },
      reviewed_at: '2026-12-05T10:00:00Z',
      review_note: null,
      file: hasFile
        ? {
            id: 'file-active-1',
            status: 'active',
            original_filename: 'queues.pdf',
            file_kind: 'pdf',
            content_type: 'application/pdf',
            size_bytes: 4096,
            completed_at: '2026-12-06T10:00:00Z',
          }
        : null,
      session_starts_at: sessionStartsAt,
      session_ends_at: sessionEndsAt,
      session_room: sessionRoom,
      display_order: displayOrder,
      speaker_share_slides: true,
      admin_share_slides_approved: adminApprovedSlides,
      slides_shared_publicly: hasFile && adminApprovedSlides,
      submitted_at: '2026-12-01T09:00:00Z',
      updated_at: '2026-12-06T10:00:00Z',
    });

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: currentAdminId,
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
      if (url === '/api/v1/events/ev-1') {
        return new Response(
          JSON.stringify({
            id: 'ev-1',
            title: 'Vietnam Systems Conf',
            description: 'Conference',
            status: 'published',
            starts_at: '2026-12-20T01:00:00Z',
            ends_at: '2026-12-20T10:00:00Z',
            timezone: 'Asia/Ho_Chi_Minh',
            location: { type: 'in_person', venue_name: 'Hall A', venue_address: null, online_url: null },
            capacity: 100,
            registered_count: 20,
            seats_remaining: 80,
            registration_closes_at: null,
            cancellation_deadline: null,
            speaker_application_window: { enabled: true, closes_at: null, is_open: true },
            speaker_materials_closes_at: null,
            max_speakers: 10,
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
      if (url === '/api/v1/admin/speaker-submissions/sub-adm-1') {
        return new Response(JSON.stringify(buildAdminSub()), { status: 200 });
      }
      if (
        url === '/api/v1/admin/speaker-submissions/sub-adm-1/schedule' &&
        init?.method === 'PATCH'
      ) {
        const body = JSON.parse(String(init.body)) as Record<string, unknown>;
        schedulePatches.push(body);
        if ('session_starts_at' in body) sessionStartsAt = (body.session_starts_at as string | null) ?? null;
        if ('session_ends_at' in body) sessionEndsAt = (body.session_ends_at as string | null) ?? null;
        if ('session_room' in body) sessionRoom = (body.session_room as string | null) ?? null;
        if (typeof body.display_order === 'number') displayOrder = body.display_order;
        if (typeof body.admin_share_slides_approved === 'boolean') {
          adminApprovedSlides = body.admin_share_slides_approved;
        }
        return new Response(JSON.stringify(buildAdminSub()), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/events/ev-1/notification-summary')) {
        return new Response(
          JSON.stringify({
            event_id: 'ev-1',
            outbox_status: 'sent',
            outbox_attempts: 1,
            fanout_cursor: null,
            fanout_upper_bound: null,
            recipients_created: 5,
            total: 5,
            pending: 0,
            sending: 0,
            sent: 5,
            failed: 0,
            skipped: 0,
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/events/ev-1/registrations')) {
        return new Response(
          JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 } }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/speaker-submissions')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'sub-adm-1',
                event: {
                  id: 'ev-1',
                  title: 'Vietnam Systems Conf',
                  status: 'published',
                  starts_at: '2026-12-20T01:00:00Z',
                },
                applicant: { id: 'admin-self', name: 'Speaker Applicant', email: 'applicant@example.com' },
                topic_title: 'Lock-Free Queues in Rust',
                tags: ['rust'],
                status: 'approved',
                effective_status: 'approved',
                has_file: true,
                session_starts_at: '2026-12-20T02:00:00Z',
                session_ends_at: '2026-12-20T02:45:00Z',
                session_room: 'Hội trường A',
                slides_shared_publicly: true,
                submitted_at: '2026-12-01T09:00:00Z',
                reviewed_at: '2026-12-05T10:00:00Z',
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 1 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    // 1. Self-submission with file === null -> slide approval disabled with self-approval warning
    hasFile = true;
    currentAdminId = 'admin-self';
    const selfRender = render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-adm-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/submissions/:submissionId" element={<AdminSubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Session schedule & material sharing/i)).toBeInTheDocument();
    const selfApproveBtn = screen.getByRole('button', { name: /Approve slide sharing/i });
    expect(selfApproveBtn).toBeDisabled();
    expect(screen.getByText(/cannot approve slide sharing yourself/i)).toBeInTheDocument();
    selfRender.unmount();

    // 2. Another admin, but submission.file === null -> slide approval disabled
    currentAdminId = 'admin-other';
    hasFile = false;
    const noFileRender = render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-adm-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/submissions/:submissionId" element={<AdminSubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByText(/Session schedule & material sharing/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Approve slide sharing/i })).toBeDisabled();
    noFileRender.unmount();

    // 3. Another admin with active file -> saves schedule & approves/revokes slide sharing via API-73
    hasFile = true;
    const validAdminRender = render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-adm-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/submissions/:submissionId" element={<AdminSubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const startInput = await screen.findByLabelText(/Session start time/i);
    const endInput = screen.getByLabelText(/Session end time/i);
    const roomInput = screen.getByLabelText(/Room \/ Stage/i);
    const orderInput = screen.getByLabelText(/Display order/i);

    fireEvent.change(startInput, { target: { value: '2026-12-20T09:00' } });
    fireEvent.change(endInput, { target: { value: '2026-12-20T09:45' } });
    fireEvent.change(roomInput, { target: { value: 'Hội trường A' } });
    fireEvent.change(orderInput, { target: { value: '15' } });
    fireEvent.click(screen.getByRole('button', { name: /Save session schedule/i }));

    await waitFor(() => {
      expect(schedulePatches).toHaveLength(1);
    });
    expect(schedulePatches[0]).toEqual({
      session_starts_at: '2026-12-20T02:00:00.000Z',
      session_ends_at: '2026-12-20T02:45:00.000Z',
      session_room: 'Hội trường A',
      display_order: 15,
    });

    const approveSlidesBtn = screen.getByRole('button', { name: /Approve slide sharing/i });
    expect(approveSlidesBtn).not.toBeDisabled();
    fireEvent.click(approveSlidesBtn);

    await waitFor(() => {
      expect(schedulePatches).toHaveLength(2);
    });
    expect(schedulePatches[1]).toEqual({ admin_share_slides_approved: true });
    expect(
      await screen.findByRole('button', { name: /Revoke sharing approval/i }),
    ).toBeInTheDocument();

    // Clear schedule slot
    fireEvent.click(screen.getByRole('button', { name: /Clear time slot/i }));
    await waitFor(() => {
      expect(schedulePatches).toHaveLength(3);
    });
    expect(schedulePatches[2]).toEqual({
      session_starts_at: null,
      session_ends_at: null,
    });
    expect(validAdminRender.container.querySelector('[style]')).toBeNull();
    validAdminRender.unmount();

    // 4. AdminEventDetailPage shows scheduled time/room chips and quick schedule edit link
    const eventDetailRender = render(
      <MemoryRouter initialEntries={['/admin/events/ev-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    const subsTab = await screen.findByRole('tab', { name: /Speaker proposals \(1\)/i });
    fireEvent.click(subsTab);

    expect(await screen.findByText('Lock-Free Queues in Rust')).toBeInTheDocument();
    expect(eventDetailRender.container.textContent).toContain('12/20/2026, 09:00 AM – 09:45 AM');
    expect(screen.getByText('Hội trường A')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Schedule/i })).toHaveAttribute(
      'href',
      '/admin/submissions/sub-adm-1#schedule',
    );
    expect(eventDetailRender.container.querySelector('[style]')).toBeNull();
  });
});
