import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { AuthProvider } from '../../context/AuthContext';
import { useEventStream } from '../../hooks/useEventStream';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AdminUserDetailView, UserRegistrationHistoryResponse, UserView } from '../../types/api';
import { AdminUserDetailPage } from './AdminUserDetailPage';

vi.mock('../../hooks/useEventStream', () => ({
  useEventStream: vi.fn(),
  useEventStreamSubscriptions: vi.fn(),
}));

function makeAdminActor(): UserView {
  return {
    id: 'admin-actor-1',
    email: 'admin@example.com',
    name: 'Admin Reviewer',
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
      complete: false,
      missing_fields: [],
    },
  };
}

function makeTargetUser(overrides: Partial<AdminUserDetailView> = {}): AdminUserDetailView {
  return {
    id: 'user-target-1',
    email: 'member@example.com',
    name: 'Nguyễn Minh Quân',
    role: 'user',
    status: 'active',
    status_reason: null,
    status_changed_at: null,
    deactivated_at: null,
    last_login_at: '2026-11-10T03:00:00Z',
    email_verified: false,
    email_verified_at: null,
    verification: {
      status: 'unverified',
      method: null,
      verified_at: null,
    },
    email_ownership: {
      status: 'unproven',
      verified_at: null,
    },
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
    created_at: '2026-06-01T00:00:00Z',
    registration_count: 4,
    pending_application_count: 1,
    speaker_submission_count: 2,
    verification_audit: null,
    ownership_audit: null,
    attendance_summary: {
      checked_in_attendee_count: 0,
      checked_in_speaker_count: 0,
      tracked_completed_registered_count: 0,
      no_show_count: 0,
      cancelled_after_approval: 0,
      admin_revoked: 0,
      last_checked_in_at: null,
    },
    ...overrides,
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

const emptyHistory = {
  data: [],
  meta: { page: 1, page_size: 20, total_items: 0, total_pages: 0 },
};

function isInitialHistoryRequest(url: string, userId: string) {
  const detailUrl = `/api/v1/admin/users/${userId}`;
  return url === `${detailUrl}/attendance?outcome=all&page=1&page_size=20`
    || url === `${detailUrl}/registrations?page=1&page_size=20`;
}

describe('AdminUserDetailPage characterization suite', () => {
  beforeEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
    vi.clearAllMocks();
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
  });

  it.each(['working', 'student', 'empty'] as const)('renders the %s applicant profile', async (kind) => {
    const target = makeTargetUser();
    if (kind !== 'empty') {
      target.profile = {
        ...target.profile,
        occupation_status: kind,
        job_title: kind === 'working' ? 'Cloud engineer' : null,
        company_name: kind === 'working' ? 'Example Cloud' : null,
        school_name: kind === 'student' ? 'University of Science' : null,
        cloud_experience_band: '1_3',
        linkedin_url: 'https://www.linkedin.com/in/example',
        facebook_url: kind === 'working' ? 'https://www.facebook.com/example' : 'javascript:alert(1)',
      };
    }
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = String(input);
      if (url === '/api/v1/admin/users/' + target.id) return jsonResponse(target);
      if (isInitialHistoryRequest(url, target.id)) return jsonResponse(emptyHistory);
      return jsonResponse({ error: 'not_found' }, 404);
    });
    render(
      <MemoryRouter initialEntries={['/admin/users/' + target.id]}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users/:userId" element={<AdminUserDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    if (kind === 'empty') {
      expect(await screen.findByText('No applicant profile yet')).toBeInTheDocument();
      expect(screen.queryByRole('region', { name: 'Applicant profile' })).toBeNull();
      return;
    }
    const profile = within(await screen.findByRole('region', { name: 'Applicant profile' }));
    expect(profile.getByText(kind === 'working' ? 'Working professional' : 'Student')).toBeInTheDocument();
    expect(profile.getByText('1–3 years of cloud experience')).toBeInTheDocument();
    const linkedin = profile.getByRole('link', { name: /LinkedIn/ });
    expect(linkedin).toHaveAttribute('href', target.profile.linkedin_url);
    expect(linkedin).toHaveAttribute('target', '_blank');
    expect(linkedin).toHaveAttribute('rel', 'noopener noreferrer');
    if (kind === 'working') {
      expect(profile.getByText('Cloud engineer')).toBeInTheDocument();
      expect(profile.getByText('Example Cloud')).toBeInTheDocument();
      expect(profile.getByRole('link', { name: /Facebook/ })).toHaveAttribute('href', target.profile.facebook_url);
    } else {
      expect(profile.getByText('University of Science')).toBeInTheDocument();
      expect(profile.queryByRole('link', { name: /Facebook/ })).not.toBeInTheDocument();
    }
  });

  it('loads user + policy, opens VerifyAccountModal with focus trap & Escape restore, and submits verify-account', async () => {
    setCsrfToken('csrf-admin');
    let currentDetail = makeTargetUser();
    const verifyBodies: Record<string, unknown>[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith('/api/v1/me')) {
        return jsonResponse(makeAdminActor());
      }
      if (url.endsWith('/api/v1/admin/settings/email-ownership')) {
        return jsonResponse({
          require_email_ownership_for_password_reset: true,
          require_email_ownership_for_event_emails: false,
          updated_at: '2026-11-01T00:00:00Z',
          updated_by_user_id: 'admin-actor-1',
          recent_audits: [],
        });
      }
      if (isInitialHistoryRequest(url, currentDetail.id)) {
        return jsonResponse(emptyHistory);
      }
      if (url.endsWith('/verify-account') && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as Record<string, unknown>;
        verifyBodies.push(body);
        currentDetail = {
          ...currentDetail,
          email_verified: true,
          email_verified_at: '2026-11-18T10:00:00Z',
          verification: {
            status: 'verified',
            method: 'admin_manual',
            verified_at: '2026-11-18T10:00:00Z',
          },
          verification_audit: {
            id: 'aud-v-1',
            actor_user_id: 'admin-actor-1',
            method: 'admin_manual',
            source: 'admin_manual',
            verified_at: '2026-11-18T10:00:00Z',
            reason: String(body.reason ?? ''),
          },
        };
        return jsonResponse(currentDetail);
      }
      if (url.endsWith(`/api/v1/admin/users/${currentDetail.id}`)) {
        return jsonResponse(currentDetail);
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/users/user-target-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users/:userId" element={<AdminUserDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Nguyễn Minh Quân' })).toBeInTheDocument();
    const policySummary = await screen.findByText(
      /password reset by email currently requires email ownership verification/i,
    );
    expect(policySummary.tagName).toBe('P');
    expect(policySummary).toHaveTextContent('Manual verification allows sign-in only.');
    expect(container.querySelector('[style]')).toBeNull();
    const ownershipLog = screen.getByText('Email ownership log');
    const disclosure = ownershipLog.closest('details');
    expect(disclosure).toBeInTheDocument();
    expect(disclosure).not.toHaveAttribute('open');
    expect(disclosure).toHaveClass('border-t', 'border-x-0', 'border-b-0');
    const accountLog = screen.getByText('Account verification log');
    expect(accountLog.closest('details')).toBeInTheDocument();
    expect(accountLog.closest('details')).not.toHaveAttribute('open');
    fireEvent.click(accountLog);
    expect(accountLog.closest('details')).toHaveAttribute('open');
    fireEvent.click(ownershipLog);
    expect(disclosure).toHaveAttribute('open');
    expect(within(disclosure!).getByText('No email ownership evidence has been recorded.')).toBeInTheDocument();

    const triggerBtn = screen.getByRole('button', { name: /Verify account/i });
    triggerBtn.focus();
    fireEvent.click(triggerBtn);

    const dialog = await screen.findByRole('dialog');
    const reasonField = within(dialog).getByLabelText(/Verification reason/i) as HTMLTextAreaElement;
    expect(document.activeElement).toBe(reasonField);

    // Tab trap keeps focus inside dialog
    const confirmBtn = within(dialog).getByRole('button', { name: /Confirm verification/i });
    const closeBtn = within(dialog).getByRole('button', {
      name: /Close verify account dialog/i,
    });
    confirmBtn.focus();
    fireEvent.keyDown(window, { key: 'Tab' });
    expect(document.activeElement).toBe(closeBtn);

    closeBtn.focus();
    fireEvent.keyDown(window, { key: 'Tab', shiftKey: true });
    expect(document.activeElement).toBe(confirmBtn);

    // Escape closes and restores focus to trigger button
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
    await waitFor(() => {
      expect(document.activeElement).toBe(triggerBtn);
    });

    // Reopen, test NUL validation, then submit valid verification
    fireEvent.click(triggerBtn);
    const reopened = await screen.findByRole('dialog');
    fireEvent.change(within(reopened).getByLabelText(/Verification reason/i), {
      target: { value: 'bad\0reason' },
    });
    fireEvent.click(within(reopened).getByRole('button', { name: /Confirm verification/i }));
    expect(within(reopened).getByText('The reason contains an invalid character.')).toBeInTheDocument();

    fireEvent.change(within(reopened).getByLabelText(/Verification reason/i), {
      target: { value: '  Đối chiếu CCCD hợp lệ  ' },
    });
    fireEvent.click(within(reopened).getByRole('button', { name: /Confirm verification/i }));

    await waitFor(() => {
      expect(verifyBodies).toEqual([{ confirm: true, reason: 'Đối chiếu CCCD hợp lệ' }]);
    });
    expect(await screen.findByText(/Verified account for Nguyễn Minh Quân/i)).toBeInTheDocument();
    expect(screen.getByText('Account verified')).toBeInTheDocument();
  });

  it('handles role updates, mandatory suspend reason modal, and reactivation', async () => {
    setCsrfToken('csrf-admin');
    let currentDetail = makeTargetUser({ email_verified: true });
    const calls: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith('/api/v1/me')) {
        return jsonResponse(makeAdminActor());
      }
      if (url.endsWith('/api/v1/admin/settings/email-ownership')) {
        return jsonResponse({
          require_email_ownership_for_password_reset: false,
          require_email_ownership_for_event_emails: false,
          updated_at: null,
          updated_by_user_id: null,
          recent_audits: [],
        });
      }
      if (isInitialHistoryRequest(url, currentDetail.id)) {
        return jsonResponse(emptyHistory);
      }
      if (url.endsWith('/role') && init?.method === 'PATCH') {
        const body = JSON.parse(String(init.body)) as { role: 'user' | 'admin' };
        calls.push(`role:${body.role}`);
        currentDetail = { ...currentDetail, role: body.role };
        return jsonResponse(currentDetail);
      }
      if (url.endsWith('/suspend') && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as { reason: string };
        calls.push(`suspend:${body.reason}`);
        currentDetail = {
          ...currentDetail,
          role: 'user',
          status: 'suspended',
          status_reason: body.reason,
          status_changed_at: '2026-11-18T11:00:00Z',
        };
        return jsonResponse(currentDetail);
      }
      if (url.endsWith('/reactivate') && init?.method === 'POST') {
        calls.push('reactivate');
        currentDetail = {
          ...currentDetail,
          status: 'active',
          status_reason: null,
          status_changed_at: '2026-11-18T12:00:00Z',
        };
        return jsonResponse(currentDetail);
      }
      if (url.endsWith(`/api/v1/admin/users/${currentDetail.id}`)) {
        return jsonResponse(currentDetail);
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={['/admin/users/user-target-1']}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users/:userId" element={<AdminUserDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const roleSettings = await screen.findByText('Role & account status');
    expect(roleSettings.closest('details')).toBeInTheDocument();
    expect(roleSettings.closest('details')).not.toHaveAttribute('open');
    fireEvent.click(roleSettings);
    expect(roleSettings.closest('details')).toHaveAttribute('open');
    const roleSelect = (await screen.findByLabelText(
      'Role for Nguyễn Minh Quân',
    )) as HTMLSelectElement;
    expect(roleSelect.value).toBe('user');

    // Change role to admin and back to user
    fireEvent.change(roleSelect, { target: { value: 'admin' } });
    expect(
      await screen.findByText(/Changed role for Nguyễn Minh Quân to Admin/i),
    ).toBeInTheDocument();
    fireEvent.change(roleSelect, { target: { value: 'user' } });
    expect(
      await screen.findByText(/Changed role for Nguyễn Minh Quân to User/i),
    ).toBeInTheDocument();

    // Suspend requires non-empty reason
    fireEvent.click(screen.getByRole('button', { name: 'Suspend account' }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm suspension' }));
    expect(within(dialog).getByText('Enter a reason for suspending the account.')).toBeInTheDocument();

    fireEvent.change(within(dialog).getByLabelText(/Suspension reason/i), {
      target: { value: 'Vi phạm nội quy' },
    });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm suspension' }));

    expect(await screen.findByText('Suspended')).toBeInTheDocument();
    expect(screen.getByText('Reason: Vi phạm nội quy')).toBeInTheDocument();

    // Reactivate
    fireEvent.click(screen.getByRole('button', { name: 'Reactivate account' }));
    expect(await screen.findByText('Active')).toBeInTheDocument();
    expect(calls).toEqual([
      'role:admin',
      'role:user',
      'suspend:Vi phạm nội quy',
      'reactivate',
    ]);
  });

  it('preserves SSE refresh and role mutation guards while updating the current registration page', async () => {
    setCsrfToken('csrf-admin');
    let detail = makeTargetUser({
      id: 'f572aad4-5763-4a9c-a7b7-54755a4209d8',
      registration_count: 22,
    });
    const detailUrl = `/api/v1/admin/users/${detail.id}`;
    const routeUrl = `/api/v1/admin/users/${detail.id.toUpperCase()}`;
    let staleDetail: ((response: Response) => void) | undefined;
    let holdDetail = false;
    const registrationRequests: string[] = [];
    const attendanceRequests: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = String(input);
      if (url === '/api/v1/me') return jsonResponse(makeAdminActor());
      if (url === routeUrl) {
        if (holdDetail) {
          return new Promise<Response>((resolve) => { staleDetail = resolve; });
        }
        return jsonResponse(detail);
      }
      if (url === '/api/v1/admin/settings/email-ownership') {
        return jsonResponse({
          require_email_ownership_for_password_reset: false,
          require_email_ownership_for_event_emails: false,
          updated_at: null,
          updated_by_user_id: null,
          recent_audits: [],
        });
      }
      if (
        url === `${routeUrl}/attendance?outcome=all&page=1&page_size=20`
        || url === `${routeUrl}/attendance?outcome=all&page=2&page_size=20`
      ) {
        attendanceRequests.push(url);
        const page = url.endsWith('page=2&page_size=20') ? 2 : 1;
        return jsonResponse({
          data: [{
            participation_id: '6765a650-db88-42f2-960b-97a0af7c7d96',
            participation_type: 'attendee',
            participation_status: 'registered',
            outcome: 'checked_in',
            check_in_method: 'manual',
            checked_in_at: '2026-12-20T02:00:00Z',
            event: {
              id: '798d8438-4f63-4eda-8754-81740d593e92',
              title: `Attendance page ${page}`,
              status: 'completed',
              starts_at: '2026-12-20T02:00:00Z',
              ends_at: '2026-12-20T05:00:00Z',
            },
          }],
          meta: { page, page_size: 20, total_items: 21, total_pages: 2 },
        });
      }
      if (
        url === `${detailUrl}/registrations?page=1&page_size=20`
        || url === `${detailUrl}/registrations?page=2&page_size=20`
      ) {
        registrationRequests.push(url);
        const page = url.endsWith('page=2&page_size=20') ? 2 : 1;
        const registrationHistory: UserRegistrationHistoryResponse = {
          data: [{
            registration_id: '355ece5c-33b0-42a4-a464-6333027c4775',
            status: 'pending',
            applied_at: '2026-11-01T00:00:00Z',
            event: {
              id: '798d8438-4f63-4eda-8754-81740d593e92',
              title: `Registration page ${page}`,
              status: 'published',
              starts_at: '2026-12-20T02:00:00Z',
              ends_at: '2026-12-20T05:00:00Z',
            },
            reason: 'Learn about the cloud.',
            can_view_application: true,
          }],
          meta: { page, page_size: 20, total_items: detail.registration_count, total_pages: 2 },
        };
        return jsonResponse(registrationHistory);
      }
      if (url === `${detailUrl}/role` && init?.method === 'PATCH') {
        detail = { ...detail, role: 'admin' };
        return jsonResponse(detail);
      }
      return jsonResponse({ error: 'not_found' }, 404);
    });

    render(
      <MemoryRouter initialEntries={[routeUrl.replace('/api/v1', '')]}>
        <AuthProvider>
          <Routes>
            <Route path="/admin/users/:userId" element={<AdminUserDetailPage />} />
          </Routes>
        </AuthProvider>
      </MemoryRouter>,
    );

    const history = within(await screen.findByRole('region', { name: 'Registration history' }));
    const historyHeading = history.getByRole('heading');
    expect(screen.getByRole('heading', { name: 'Event participation' })
      .compareDocumentPosition(historyHeading) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(historyHeading.compareDocumentPosition(screen.getByRole('heading', { name: 'Check-in history & attendance' }))
      & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(await history.findByRole('link', { name: 'Registration page 1' })).toBeInTheDocument();
    const [pagination] = history.getAllByRole('navigation', { name: 'Pagination' });
    fireEvent.click(within(pagination).getByRole('button', { name: 'Next' }));
    expect(await history.findByRole('link', { name: 'Registration page 2' })).toBeInTheDocument();
    expect(await screen.findByRole('link', { name: 'Attendance page 1' })).toBeInTheDocument();
    expect(attendanceRequests).toEqual([`${routeUrl}/attendance?outcome=all&page=1&page_size=20`]);

    const [, , attendancePagination] = screen.getAllByRole('navigation', { name: 'Pagination' });
    fireEvent.click(within(attendancePagination).getByRole('button', { name: 'Next' }));
    expect(await screen.findByRole('link', { name: 'Attendance page 2' })).toBeInTheDocument();
    expect(registrationRequests).toHaveLength(2);
    expect(history.getByRole('link', { name: 'Registration page 2' })).toBeInTheDocument();

    const subscriptions = vi.mocked(useEventStream).mock.calls.map(([options]) => options);
    const users = subscriptions.find((options) => options.topics.includes('admin:users'))!;
    const settings = subscriptions.find((options) => options.topics.includes('admin:settings'))!;
    expect(users.module).toBe('realtime.admin_dashboard');
    expect(settings.module).toBe('realtime.admin_dashboard');

    await act(async () => settings.onEvent([]));
    await act(async () => users.onEvent([]));
    expect(registrationRequests).toHaveLength(2);
    expect(history.getByRole('link', { name: 'Registration page 2' })).toBeInTheDocument();

    detail = { ...detail, registration_count: 23 };
    await act(async () => users.onEvent([]));
    await waitFor(() => expect(history.getAllByText('Page 2 of 2 · 23 total items')).toHaveLength(2));
    expect(registrationRequests).toEqual([
      `${detailUrl}/registrations?page=1&page_size=20`,
      `${detailUrl}/registrations?page=2&page_size=20`,
      `${detailUrl}/registrations?page=2&page_size=20`,
    ]);

    holdDetail = true;
    await act(async () => users.onResync?.({ reason: 'reconnected' }));
    expect(staleDetail).toBeDefined();
    const outdatedDetail = { ...detail, registration_count: 22 };
    fireEvent.click(screen.getByText('Role & account status'));
    const role = screen.getByLabelText(`Role for ${detail.name}`);
    fireEvent.change(role, { target: { value: 'admin' } });
    expect(await screen.findByText(`Changed role for ${detail.name} to Admin.`)).toBeInTheDocument();
    await act(async () => staleDetail?.(Response.json(outdatedDetail)));

    expect(role).toHaveValue('admin');
    expect(history.getAllByText('Page 2 of 2 · 23 total items')).toHaveLength(2);
    expect(registrationRequests).toHaveLength(3);
    expect(attendanceRequests).toEqual([
      `${routeUrl}/attendance?outcome=all&page=1&page_size=20`,
      `${routeUrl}/attendance?outcome=all&page=2&page_size=20`,
    ]);
  });
});
