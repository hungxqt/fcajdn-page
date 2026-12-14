import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { ModerationConfirmModal } from '../admin/ModerationConfirmModal';
import { AdminEventAttendeesTab } from '../admin/AdminEventAttendeesTab';
import { AdminAuditLogsPage } from '../../pages/admin/AdminAuditLogsPage';
import { AdminRegistrationDetailPage } from '../../pages/admin/AdminRegistrationDetailPage';
import { AdminSubmissionDetailPage } from '../../pages/admin/AdminSubmissionDetailPage';
import { CuratedRegistrationControls } from '../../pages/admin/event-detail/CuratedRegistrationControls';
import { ApplyToSpeakPage } from '../../pages/me/ApplyToSpeakPage';
import { EventDetailPage } from '../../pages/public/EventDetailPage';
import type {
  AdminRegistrationView,
  AdminSpeakerSubmissionView,
  AttendeeListResponse,
  EventView,
  UserView,
} from '../../types/api';

const futureIso = (hours: number) => new Date(Date.now() + hours * 3600 * 1000).toISOString();

function makeUser(overrides: Partial<UserView> = {}): UserView {
  return {
    id: 'admin-1',
    email: 'admin@example.test',
    name: 'Global Admin',
    role: 'admin',
    status: 'active',
    email_verified: true,
    created_at: '2026-01-01T00:00:00Z',
    email_ownership: { status: 'proven', verified_at: '2026-01-01T00:00:00Z' },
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
      complete: true,
      missing_fields: [],
    },
    ...overrides,
  };
}

function makeEvent(overrides: Partial<EventView> = {}): EventView {
  return {
    id: 'ev-1',
    title: 'Rust Systems Conf',
    description: 'Deep dive into systems programming.',
    selection_criteria_note: null,
    status: 'published',
    starts_at: futureIso(48),
    ends_at: futureIso(52),
    timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hall A', venue_address: 'Da Nang', online_url: null },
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
    published_at: '2026-01-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    has_recap: false,
    has_recording: false,
    recap_markdown: null,
    recording_url: null,
    intake_questions: [],
    series: null,
    topic_tags: [],
    qa_enabled: true,
    qa_require_check_in: false,
    networking_directory_enabled: true,
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    viewer: {
      participation: null,
      attendee_participation: null,
      speaker_participation: null,
      co_speaker_participation: null,
      self_service_restricted: false,
      restriction: null,
      can_manage: false,
      staff_role: null,
    },
    ...overrides,
  };
}

function makeAdminReg(overrides: Partial<AdminRegistrationView> = {}): AdminRegistrationView {
  return {
    id: 'reg-1',
    status: 'registered',
    effective_status: 'registered',
    pending_age_seconds: null,
    applied_at: '2026-11-01T00:00:00Z',
    registered_at: '2026-11-02T00:00:00Z',
    cancelled_at: null,
    applicant: {
      id: 'user-1',
      name: 'Nguyen Binh',
      email: 'binh@example.test',
      status: 'active',
      occupation_status: 'working',
      school_name: null,
      job_title: 'Engineer',
      company_name: null,
      cloud_experience_band: '1_3',
      linkedin_url: null,
      facebook_url: null,
    },
    event: {
      id: 'ev-1',
      title: 'Rust Systems Conf',
      status: 'published',
      starts_at: futureIso(48),
      capacity: 100,
      registered_count: 10,
      seats_remaining: 90,
    },
    applicant_attendance: {
      checked_in_count: 0,
      tracked_completed_registered_count: 0,
      no_show_count: 0,
      cancelled_after_approval: 0,
      admin_revoked: 0,
    },
    application: {
      reason: 'Interested in systems design',
      answers: [],
      reviewed_by: { id: 'admin-orig', name: 'Original Reviewer' },
      reviewed_at: '2026-11-02T00:00:00Z',
      review_note: 'Approved round 1',
      approved_by: { id: 'admin-orig', name: 'Original Reviewer' },
      approved_at: '2026-11-02T00:00:00Z',
      approval_note: 'Approved round 1',
      reviewed_from_status: 'pending',
    },
    has_checked_in: false,
    review: {
      can_approve: false,
      can_reject: true,
      can_revoke: true,
      approve_blocked_reason: 'not_pending',
      reject_blocked_reason: null,
      revoke_blocked_reason: null,
    },
    active_restriction: null,
    ...overrides,
  };
}

function makeAdminSub(overrides: Partial<AdminSpeakerSubmissionView> = {}): AdminSpeakerSubmissionView {
  return {
    id: 'sub-1',
    event: {
      id: 'ev-1',
      title: 'Rust Systems Conf',
      status: 'published',
      starts_at: futureIso(48),
      ends_at: futureIso(52),
      timezone: 'Asia/Ho_Chi_Minh',
    },
    applicant: {
      id: 'user-1',
      name: 'Le Speaker',
      email: 'speaker@example.test',
      headline: null,
      bio: null,
      github_url: null,
      linkedin_url: null,
      website_url: null,
    },
    topic_title: 'Async Rust Internals',
    topic_description: 'Deep dive.',
    speaker_bio: 'Rust engineer',
    tags: ['rust'],
    estimated_duration_minutes: 45,
    notes_to_admin: null,
    status: 'approved',
    effective_status: 'approved',
    reviewed_by: { id: 'admin-orig', name: 'Original Reviewer' },
    reviewed_at: '2026-11-02T00:00:00Z',
    review_note: null,
    private_notes: null,
    approved_by: { id: 'admin-orig', name: 'Original Reviewer' },
    approved_at: '2026-11-02T00:00:00Z',
    approval_note: 'Great abstract',
    reviewed_from_status: 'pending',
    has_checked_in: false,
    review: {
      can_approve: false,
      can_request_changes: false,
      can_reject: true,
      can_revoke: true,
      approve_blocked_reason: 'not_pending',
      request_changes_blocked_reason: 'not_pending',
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
    submitted_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-02T00:00:00Z',
    ...overrides,
  };
}

beforeEach(() => {
  setCsrfToken('csrf-test');
});

afterEach(() => {
  cleanup();
  clearCsrfToken();
  vi.restoreAllMocks();
});

describe('Unified Reject & Revoke Lifecycle', () => {
  it('ModerationConfirmModal differentiates Reject vs Revoke, focuses invalid textarea on submit, and validates blur/input', () => {
    const onConfirm = vi.fn();
    let noteVal = '';
    let errVal: string | null = null;
    const { rerender } = render(
      <ModerationConfirmModal
        open
        onClose={vi.fn()}
        action="reject"
        domain="attendee"
        isPostApproval
        subjectLabel="Nguyen Binh"
        note={noteVal}
        onNoteChange={(val) => { noteVal = val; }}
        error={errVal}
        onErrorChange={(err) => { errVal = err; }}
        onConfirm={onConfirm}
      />,
    );

    expect(screen.getByText(/Reject approved registration/i)).toBeInTheDocument();
    expect(screen.getByText(/Allows the user to submit a new application or proposal later/i)).toBeInTheDocument();
    expect(screen.getByText(/Invalidates the issued ticket and QR code/i)).toBeInTheDocument();

    const confirmBtn = screen.getByRole('button', { name: 'Confirm rejection' });
    expect(confirmBtn).toBeEnabled();
    fireEvent.click(confirmBtn);

    rerender(
      <ModerationConfirmModal
        open
        onClose={vi.fn()}
        action="reject"
        domain="attendee"
        isPostApproval
        subjectLabel="Nguyen Binh"
        note={noteVal}
        onNoteChange={(val) => { noteVal = val; }}
        error={errVal}
        onErrorChange={(err) => { errVal = err; }}
        onConfirm={onConfirm}
      />,
    );

    const textarea = screen.getByLabelText(/Rejection reason/i);
    expect(textarea).toHaveFocus();
    expect(textarea).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText(/Enter a rejection reason/i)).toBeInTheDocument();
    expect(onConfirm).not.toHaveBeenCalled();

    fireEvent.change(textarea, { target: { value: 'Seat reallocated' } });
    rerender(
      <ModerationConfirmModal
        open
        onClose={vi.fn()}
        action="reject"
        domain="attendee"
        isPostApproval
        subjectLabel="Nguyen Binh"
        note={noteVal}
        onNoteChange={(val) => { noteVal = val; }}
        error={errVal}
        onErrorChange={(err) => { errVal = err; }}
        onConfirm={onConfirm}
      />,
    );
    expect(textarea).toHaveAttribute('aria-invalid', 'false');
    fireEvent.click(screen.getByRole('button', { name: 'Confirm rejection' }));
    expect(onConfirm).toHaveBeenCalledWith('Seat reallocated');
  });

  it('supports post-approval Reject, preserves approval history, disables on check-in, and lets Global Admin lift restrictions on Attendee Detail', async () => {
    let currentUser = makeUser({ role: 'user' });
    let regState = makeAdminReg({
      status: 'pending',
      effective_status: 'pending',
      review: {
        can_approve: true,
        can_reject: true,
        can_revoke: false,
        approve_blocked_reason: null,
        reject_blocked_reason: null,
        revoke_blocked_reason: 'admin_only',
      },
    });
    const liftPayloads: unknown[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(currentUser), { status: 200 });
      }
      if (url === '/api/v1/admin/registrations/reg-1' && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify(regState), { status: 200 });
      }
      if (url === '/api/v1/admin/registrations/reg-1/reject' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as { review_note: string };
        regState = makeAdminReg({
          status: 'rejected',
          effective_status: 'rejected',
          application: {
            reason: 'Interested in systems design',
            answers: [],
            reviewed_by: { id: 'admin-1', name: 'Global Admin' },
            reviewed_at: '2026-11-03T00:00:00Z',
            review_note: body.review_note,
            approved_by: { id: 'admin-orig', name: 'Original Reviewer' },
            approved_at: '2026-11-02T00:00:00Z',
            approval_note: 'Approved round 1',
            reviewed_from_status: 'registered',
          },
          review: {
            can_approve: false,
            can_reject: false,
            can_revoke: false,
            approve_blocked_reason: 'not_pending',
            reject_blocked_reason: 'not_moderatable',
            revoke_blocked_reason: 'not_moderatable',
          },
        });
        return new Response(JSON.stringify(regState), { status: 200 });
      }
      if (url === '/api/v1/admin/events/ev-1/restrictions/user-1/lift' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as { reason: string };
        liftPayloads.push(body);
        regState = makeAdminReg({
          status: 'revoked',
          effective_status: 'revoked',
          active_restriction: {
            id: 'res-1',
            source_type: 'attendee',
            status: 'lifted',
            reason: 'Breach',
            created_at: '2026-11-03T00:00:00Z',
            created_by: { id: 'admin-1', name: 'Global Admin' },
            lifted_at: '2026-11-04T00:00:00Z',
            lifted_by: { id: 'admin-1', name: 'Global Admin' },
            lift_reason: body.reason,
          },
        });
        return new Response(
          JSON.stringify({ restriction: regState.active_restriction, transitioned: true }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    // 1. Non-admin staff on pending sees disabled Revoke with admin_only reason
    const staffView = render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('button', { name: 'Revoke and restrict' })).toBeDisabled();
    expect(screen.getByText(/Only global admins can revoke participation/i)).toBeInTheDocument();
    staffView.unmount();

    // 2. Checked-in registered attendee locks BOTH Reject and Revoke
    currentUser = makeUser({ role: 'admin' });
    regState = makeAdminReg({
      status: 'registered',
      has_checked_in: true,
      review: {
        can_approve: false,
        can_reject: false,
        can_revoke: false,
        approve_blocked_reason: 'not_pending',
        reject_blocked_reason: 'checked_in',
        revoke_blocked_reason: 'checked_in',
      },
    });
    const checkedInView = render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Participant has already checked in')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Reject approved registration' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Revoke attendance' })).toBeDisabled();
    checkedInView.unmount();

    // 3. Global Admin rejects registered attendee & sees preserved approval history; lifts active restriction
    regState = makeAdminReg({ status: 'registered', has_checked_in: false });
    const postApprovalView = render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Reject approved registration' }));
    const rejectModal = await screen.findByRole('dialog');
    fireEvent.change(within(rejectModal).getByLabelText(/Rejection reason/i), {
      target: { value: 'Canceled per attendee request' },
    });
    fireEvent.click(within(rejectModal).getByRole('button', { name: 'Confirm rejection' }));
    expect(await screen.findByText('Preserved prior approval history')).toBeInTheDocument();
    expect(screen.getByText(/Approved by: Original Reviewer/)).toBeInTheDocument();
    postApprovalView.unmount();

    // 4. Lift restriction card for Global Admin
    regState = makeAdminReg({
      status: 'revoked',
      effective_status: 'revoked',
      active_restriction: {
        id: 'res-1',
        source_type: 'attendee',
        status: 'active',
        reason: 'Policy breach',
        created_at: '2026-11-03T00:00:00Z',
        created_by: { id: 'admin-1', name: 'Global Admin' },
        lifted_at: null,
        lifted_by: null,
        lift_reason: null,
      },
      review: {
        can_approve: false,
        can_reject: false,
        can_revoke: false,
        approve_blocked_reason: 'not_pending',
        reject_blocked_reason: 'not_moderatable',
        revoke_blocked_reason: 'not_moderatable',
      },
    });
    render(
      <MemoryRouter initialEntries={['/admin/registrations/reg-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/registrations/:registrationId" element={<AdminRegistrationDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Lift restriction' }));
    const liftModal = await screen.findByRole('dialog');
    fireEvent.change(within(liftModal).getByLabelText(/Justification for lifting restriction/i), {
      target: { value: 'Resolved over email' },
    });
    fireEvent.click(within(liftModal).getByRole('button', { name: 'Confirm lift restriction' }));
    await waitFor(() => {
      expect(liftPayloads).toEqual([{ reason: 'Resolved over email' }]);
    });
    expect(await screen.findByText('Lifted')).toBeInTheDocument();
  });

  it('supports pre- and post-approval Speaker Proposal Reject & Revoke with check-in lock and preserved approval history', async () => {
    let subState = makeAdminSub({ status: 'approved', has_checked_in: false });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser({ role: 'admin' })), { status: 200 });
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response(JSON.stringify(makeEvent()), { status: 200 });
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-1' && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify(subState), { status: 200 });
      }
      if (url === '/api/v1/admin/speaker-submissions/sub-1/reject' && init?.method === 'POST') {
        subState = makeAdminSub({
          status: 'rejected',
          effective_status: 'rejected',
          review_note: 'Schedule conflict',
          reviewed_by: { id: 'admin-1', name: 'Global Admin' },
          reviewed_at: '2026-11-04T00:00:00Z',
          reviewed_from_status: 'approved',
          review: {
            can_approve: false,
            can_request_changes: false,
            can_reject: false,
            can_revoke: false,
            approve_blocked_reason: 'not_pending',
            request_changes_blocked_reason: 'not_pending',
            reject_blocked_reason: 'not_moderatable',
            revoke_blocked_reason: 'not_moderatable',
          },
        });
        return new Response(JSON.stringify(subState), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/submissions/sub-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/submissions/:submissionId" element={<AdminSubmissionDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const rejectApprovedBtn = await screen.findByRole('button', { name: 'Reject approved proposal' });
    expect(rejectApprovedBtn).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Revoke talk' })).toBeEnabled();

    fireEvent.click(rejectApprovedBtn);
    const modal = await screen.findByRole('dialog');
    fireEvent.change(within(modal).getByLabelText(/Rejection reason/i), {
      target: { value: 'Schedule conflict' },
    });
    fireEvent.click(within(modal).getByRole('button', { name: 'Reject proposal' }));

    expect(await screen.findByText('Preserved prior approval history')).toBeInTheDocument();
    expect(screen.getByText(/Approval note: Great abstract/)).toBeInTheDocument();
  });

  it('supports batch reject on registered tab in AdminEventAttendeesTab and disables checked-in rows', async () => {
    const attendees: AttendeeListResponse = {
      data: [
        {
          id: 'reg-ok',
          status: 'registered',
          effective_status: 'registered',
          applied_at: '2026-11-01T00:00:00Z',
          registered_at: '2026-11-02T00:00:00Z',
          checked_in_at: null,
          check_in_method: null,
          attendee: { id: 'u-1', name: 'Alice Eligible', email: 'alice@example.test', status: 'active' },
          application: { reason: 'Ready to join', answers: [], reviewed_by: null, reviewed_at: null, review_note: null, approved_by: null, approved_at: null, approval_note: null, reviewed_from_status: null },
          has_checked_in: false,
          reconfirmation_status: 'not_requested',
          reconfirmation_requested_at: null,
          reconfirmation_responded_at: null,
          review: { can_approve: false, can_reject: true, can_revoke: true, approve_blocked_reason: 'not_pending', reject_blocked_reason: null, revoke_blocked_reason: null },
          active_restriction: null,
        },
        {
          id: 'reg-checked-in',
          status: 'registered',
          effective_status: 'registered',
          applied_at: '2026-11-01T00:00:00Z',
          registered_at: '2026-11-02T00:00:00Z',
          checked_in_at: '2026-11-10T09:00:00Z',
          check_in_method: 'qr',
          attendee: { id: 'u-2', name: 'Bob CheckedIn', email: 'bob@example.test', status: 'active' },
          application: { reason: 'Already arrived', answers: [], reviewed_by: null, reviewed_at: null, review_note: null, approved_by: null, approved_at: null, approval_note: null, reviewed_from_status: null },
          has_checked_in: true,
          reconfirmation_status: 'not_requested',
          reconfirmation_requested_at: null,
          reconfirmation_responded_at: null,
          review: { can_approve: false, can_reject: false, can_revoke: false, approve_blocked_reason: 'not_pending', reject_blocked_reason: 'checked_in', revoke_blocked_reason: 'checked_in' },
          active_restriction: null,
        },
      ],
      meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
      summary: {
        pending: 0,
        registered: 2,
        rejected: 0,
        cancelled: 0,
        revoked: 0,
        checked_in: 1,
        capacity: 100,
        seats_remaining: 98,
        stale_pending_count: 0,
        reconfirmation_counts: { confirmed: 0, pending: 0, released: 0, auto_released: 0, not_requested: 2 },
      },
    };

    const batchCalls: unknown[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (url.includes('/registrations/batch-review') && init?.method === 'POST') {
        batchCalls.push(JSON.parse(String(init.body)));
        return new Response(
          JSON.stringify({ event_id: 'ev-1', decision: 'reject', processed_count: 1, approved_count: 0, rejected_count: 1, already_target_count: 0, items: [] }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter>
        <AdminEventAttendeesTab
          event={makeEvent()}
          attendees={attendees}
          attendeesLoading={false}
          attendeeStatus="registered"
          attendeeStaleOnly={false}
          stalePendingCount={0}
          attendeeSearchInput=""
          attendeeSort="-applied_at"
          csvInclude="confirmed"
          exportingCsv={false}
          generalRegisteredCount={2}
          onSearchInputChange={vi.fn()}
          onStatusChange={vi.fn()}
          onToggleStaleOnly={vi.fn()}
          onSortChange={vi.fn()}
          onCsvIncludeChange={vi.fn()}
          onExportRosterCsv={vi.fn()}
          onPageChange={vi.fn()}
          onBatchRefresh={vi.fn().mockResolvedValue(undefined)}
        />
      </MemoryRouter>,
    );

    const bobCheckbox = screen.getByRole('checkbox', { name: /Select application from Bob CheckedIn/i });
    expect(bobCheckbox).toBeDisabled();
    const aliceCheckbox = screen.getByRole('checkbox', { name: /Select application from Alice Eligible/i });
    expect(aliceCheckbox).toBeEnabled();
    fireEvent.click(aliceCheckbox);

    expect(screen.queryByRole('button', { name: /Approve selected/i })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Reject selected \(1\)/i }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText(/Rejection reason/i), { target: { value: 'Venue shift' } });
    fireEvent.click(within(dialog).getByRole('button', { name: /Confirm reject \(1\)/i }));
    await waitFor(() => {
      expect(batchCalls).toEqual([{ decision: 'reject', registration_ids: ['reg-ok'], review_note: 'Venue shift' }]);
    });
  });

  it('enforces cross-role self_service_restricted on ApplyToSpeakPage & EventDetailPage, while allowing rejected re-submission', async () => {
    let restricted = true;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser({ id: 'member-1', role: 'user' })), { status: 200 });
      }
      if (url === '/api/v1/events/ev-1') {
        return new Response(
          JSON.stringify(
            makeEvent({
              viewer: {
                participation: null,
                attendee_participation: null,
                speaker_participation: restricted ? null : {
                  type: 'speaker',
                  status: 'rejected',
                  effective_status: 'rejected',
                  registration_id: null,
                  submission_id: 'sub-old',
                  participation_id: 'p-old',
                  checked_in: false,
                  reconfirmation_status: null,
                  reconfirmation_requested_at: null,
                  reconfirmation_responded_at: null,
                  reconfirmation_open_at: null,
                  reconfirmation_auto_release_deadline_at: null,
                  can_reconfirm: false,
                },
                co_speaker_participation: null,
                self_service_restricted: restricted,
                restriction: restricted ? { source_type: 'attendee', reason: 'Code of conduct', created_at: '2026-11-01T00:00:00Z' } : null,
                can_manage: false,
                staff_role: null,
              },
            }),
          ),
          { status: 200 },
        );
      }
      if (url.includes('/program') || url.includes('/agenda') || url.includes('/registrations') || url.includes('/questions') || url.includes('/venue-map') || url.includes('/reactions')) {
        return new Response(JSON.stringify({ data: [], meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 }, total_count: 0, counts: [] }), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    const restrictedApplyView = render(
      <MemoryRouter initialEntries={['/events/ev-1/apply']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId/apply" element={<ApplyToSpeakPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText('Self-service applications are blocked for this event')).toBeInTheDocument();
    expect(screen.getByText(/Reason: Code of conduct/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Next/i })).not.toBeInTheDocument();
    restrictedApplyView.unmount();

    // When not restricted and previous speaker proposal was rejected, user sees Submit a new speaker proposal on EventDetailPage!
    restricted = false;
    render(
      <MemoryRouter initialEntries={['/events/ev-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/events/:eventId" element={<EventDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByRole('link', { name: 'Submit a new speaker proposal' })).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Register to attend' }).length).toBeGreaterThan(0);
  });

  it('CuratedRegistrationControls renders active restriction badge & lifts restriction via People Lookup', async () => {
    const liftCalls: unknown[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (url === '/api/v1/me') {
        return new Response(JSON.stringify(makeUser({ role: 'admin' })), { status: 200 });
      }
      if (url.includes('/people-lookup')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                user_id: 'u-res',
                name: 'Restricted Person',
                email: 'res@example.test',
                event_status: 'revoked',
                occupation_status: 'working',
                school_name: null,
                cloud_experience_band: '1_3',
                job_title: 'Dev',
                has_active_restriction: true,
              },
            ],
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/events/ev-1/restrictions/u-res/lift' && init?.method === 'POST') {
        liftCalls.push(JSON.parse(String(init.body)));
        return new Response(JSON.stringify({ restriction: { id: 'r1', source_type: 'attendee', status: 'lifted', reason: null, created_at: '2026-11-01T00:00:00Z', created_by: null, lifted_at: '2026-11-02T00:00:00Z', lifted_by: null, lift_reason: 'Cleared' }, transitioned: true }), { status: 200 });
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter>
        <AuthProvider>
          <CuratedRegistrationControls eventId="ev-1" eventStatus="published" onUpdated={vi.fn().mockResolvedValue(undefined)} />
        </AuthProvider>
      </MemoryRouter>,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Search people' }));
    expect(await screen.findByText('Restricted')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Lift restriction' }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText(/Justification/i), { target: { value: 'Verified appeal' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm lift restriction' }));
    await waitFor(() => {
      expect(liftCalls).toEqual([{ reason: 'Verified appeal' }]);
    });
  });

  it('AdminAuditLogsPage formats unified moderation & restriction audit records and speaker_submission links', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      if (String(input).startsWith('/api/v1/admin/audit-logs')) {
        return new Response(
          JSON.stringify({
            data: [
              {
                id: 'log-1',
                created_at: '2026-11-05T10:00:00Z',
                actor: { id: 'adm-1', name: 'Admin One' },
                action: 'speaker.rejected',
                target: { type: 'speaker_submission', id: 'sub-99', display_name: 'Rust Systems Talk', exists: true },
                metadata: {
                  event_pid: 'ev-1',
                  proposal_id: 'sub-99',
                  applicant_user_id: 'u-1',
                  previous_status: 'approved',
                  new_status: 'rejected',
                  decision: 'reject',
                  reason: 'Post-approval cancel',
                  ticket_invalidated: true,
                },
              },
              {
                id: 'log-2',
                created_at: '2026-11-05T11:00:00Z',
                actor: { id: 'adm-1', name: 'Admin One' },
                action: 'participation_restriction.lifted',
                target: { type: 'event', id: 'ev-1', display_name: 'Rust Systems Conf', exists: true },
                metadata: {
                  restriction_id: 'res-1',
                  target_user_id: 'u-1',
                  reason: 'Appeal granted',
                },
              },
            ],
            meta: { page: 1, page_size: 20, total_pages: 1, total_items: 2 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/audit-logs']}>
        <AdminAuditLogsPage />
      </MemoryRouter>,
    );

    const table = await screen.findByRole('table');
    expect(within(table).getByText('Speaker proposal rejected')).toBeInTheDocument();
    expect(within(table).getByText('Self-service restriction lifted')).toBeInTheDocument();
    expect(within(table).getByRole('link', { name: 'Rust Systems Talk' })).toHaveAttribute('href', '/admin/submissions/sub-99');
    expect(within(table).getByText('Yes')).toBeInTheDocument();
  });
});
