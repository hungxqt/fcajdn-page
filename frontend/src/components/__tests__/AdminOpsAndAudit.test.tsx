import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, MemoryRouter, Route, RouterProvider, Routes, useLocation } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { AdminHealthPage } from '../../pages/admin/AdminHealthPage';
import { AdminAuditLogsPage } from '../../pages/admin/AdminAuditLogsPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AdminOpsHealthView, AdminAuditLogView } from '../../types/api';

function makeHealth(overrides: Partial<AdminOpsHealthView> = {}): AdminOpsHealthView {
  return {
    healthy: true,
    generated_at: '2026-11-17T16:45:00Z',
    breaches: [],
    outbox: {
      pending: 0,
      processing: 0,
      failed: 0,
      oldest_unfinished_age_secs: 0,
      expired_leases_5m: 0,
    },
    email_notifications: {
      pending: 0,
      sending: 0,
      sent_1h: 12,
      failed_1h: 0,
      pending_stale_1h: 0,
      expired_leases_5m: 0,
      bounces_24h: 0,
      complaints_24h: 0,
    },
    queue: {
      queued: 0,
      backlog_5m: 0,
      failed_1h: 0,
      failed_total: 0,
      table_missing: false,
    },
    invariants: {
      registration_counter_drift: 0,
      approved_speaker_count_drift: 0,
      published_without_outbox: 0,
      attendee_without_application: 0,
      attendee_decision_mismatch: 0,
      attendee_self_review: 0,
      active_participation_duplicates: 0,
      pending_application_count: 2,
      pending_oldest_age_secs: 180,
    },
    storage_cleanup: {
      submission_files_stale_pending: 0,
      submission_files_unpurged_1h: 0,
      submission_files_unpurged_24h: 0,
      avatars_stale_pending: 0,
      avatars_retired_unpurged_1h: 0,
      avatars_retired_unpurged_24h: 0,
      event_banners_stale_pending: 0,
      event_banners_retired_unpurged_1h: 0,
      event_banners_retired_unpurged_24h: 0,
      sponsor_logos_stale_pending: 0,
      sponsor_logos_retired_unpurged_1h: 0,
      sponsor_logos_retired_unpurged_24h: 0,
    },
    backup: {
      last_backup_age_secs: 600,
      last_backup_size_bytes: 102400,
      healthy: true,
    },
    chatops: {
      pending: 0,
      failed_1h: 0,
      expired_leases_5m: 0,
      auto_disabled_endpoints: 0,
    },
    ...overrides,
  };
}

function makeAuditLog(overrides: Partial<AdminAuditLogView> = {}): AdminAuditLogView {
  return {
    id: '018f0000-0000-7000-8000-000000000099',
    action: 'event.cancelled',
    actor: {
      id: '11111111-1111-4111-8111-111111111111',
      name: 'Quản trị viên A',
    },
    target: {
      type: 'registration',
      id: '22222222-2222-4222-8222-222222222222',
      display_name: 'Nguyễn Văn B — Rust Meetup',
      exists: true,
    },
    metadata: {
      event_pid: '33333333-3333-4333-8333-333333333333',
      applicant_user_id: '44444444-4444-4444-8444-444444444444',
      reason: 'Diễn giả khách mời bổ sung',
    },
    created_at: '2026-11-17T16:40:12Z',
    ...overrides,
  };
}

function LocationProbe() {
  const loc = useLocation();
  return <div data-testid="location-search">{loc.search}</div>;
}

describe('Finding 11 — AdminHealthPage, AdminAuditLogsPage, Sidebar & RequireAdmin', () => {
  beforeEach(() => {
    clearCsrfToken();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    clearCsrfToken();
  });

  it('adds sidebar links for admins and blocks non-admins on /admin/health and /admin/audit-logs', async () => {
    setCsrfToken('csrf-admin');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'admin-1',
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
      if (url === '/api/v1/admin/ops/health') {
        return new Response(JSON.stringify(makeHealth()), { status: 200 });
      }
      if (url.startsWith('/api/v1/admin/audit-logs')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 25, total_pages: 0, total_items: 0 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const adminView = render(
      <MemoryRouter initialEntries={['/admin/health']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    const sidebar = await screen.findByRole('complementary', { name: /Admin navigation/i });
    expect(within(sidebar).getByRole('link', { name: /System status/i })).toHaveAttribute(
      'href',
      '/admin/health',
    );
    expect(within(sidebar).getByRole('link', { name: /Audit log/i })).toHaveAttribute(
      'href',
      '/admin/audit-logs',
    );
    expect(await screen.findByText('System is operating normally')).toBeInTheDocument();
    adminView.unmount();

    // Non-admin blocked on /admin/health and /admin/audit-logs
    setCsrfToken('csrf-user');
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'user-1',
            email: 'user@example.com',
            name: 'Regular User',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const blockedHealth = render(
      <MemoryRouter initialEntries={['/admin/health']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText(/Access denied/i)).toBeInTheDocument();
    blockedHealth.unmount();

    render(
      <MemoryRouter initialEntries={['/admin/audit-logs']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );
    expect(await screen.findByText(/Access denied/i)).toBeInTheDocument();
  });

  it('renders healthy and degraded system status, invariant checkmarks, and race-safe manual refresh on AdminHealthPage', async () => {
    setCsrfToken('csrf-admin');
    let callCount = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/admin/ops/health') {
        callCount += 1;
        if (callCount === 1) {
          return new Response(JSON.stringify(makeHealth()), { status: 200 });
        }
        return new Response(
          JSON.stringify(
            makeHealth({
              healthy: false,
              generated_at: '2026-11-17T16:50:00Z',
              breaches: ['outbox_failed_gt_0'],
              outbox: {
                pending: 2,
                processing: 1,
                failed: 3,
                oldest_unfinished_age_secs: 420,
                expired_leases_5m: 0,
              },
              invariants: {
                ...makeHealth().invariants,
              },
            }),
          ),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/health']}>
        <Routes>
          <Route path="/admin/health" element={<AdminHealthPage />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('System is operating normally')).toBeInTheDocument();
    expect(screen.getAllByText('OK').length).toBeGreaterThanOrEqual(7);
    const metricRows = container.querySelectorAll('.border-b.border-solid');
    expect(metricRows.length).toBeGreaterThan(0);
    for (const row of metricRows) expect(row).toHaveClass('border-x-0', 'border-t-0');

    const refresh = screen.getByRole('button', { name: /Refresh/i });
    const timestamp = () => within(refresh.parentElement!).getByText(/Last checked/).querySelector('time');
    expect(timestamp()).toHaveAttribute('datetime', '2026-11-17T16:45:00Z');
    fireEvent.click(refresh);

    expect(
      await screen.findByText(/System is degraded \(1 alert threshold\)/i),
    ).toBeInTheDocument();
    expect(screen.getByText('Outbox has failed records')).toBeInTheDocument();
    expect(timestamp()).toHaveAttribute('datetime', '2026-11-17T16:50:00Z');
    let failRefresh!: (response: Response) => void;
    vi.mocked(globalThis.fetch).mockImplementationOnce(() => new Promise((resolve) => { failRefresh = resolve; }));
    const requestsBeforeRefresh = vi.mocked(globalThis.fetch).mock.calls.length;
    fireEvent.click(refresh);
    fireEvent.click(refresh);
    await waitFor(() => expect(refresh).toHaveAttribute('aria-disabled', 'true'));
    expect(vi.mocked(globalThis.fetch)).toHaveBeenCalledTimes(requestsBeforeRefresh + 1);
    expect(timestamp()).toHaveAttribute('datetime', '2026-11-17T16:50:00Z');
    failRefresh(Response.json({ description: 'Health check unavailable' }, { status: 400 }));
    expect(await screen.findByText('Something went wrong. Please try again.')).toBeVisible();
    expect(refresh).toBeEnabled();
    expect(timestamp()).toHaveAttribute('datetime', '2026-11-17T16:50:00Z');
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('shows each data integrity alert count and destination from the current health snapshot', async () => {
    const breaches = ['published_without_outbox_gt_0', 'attendee_decision_mismatch_gt_0'];
    const snapshot = (outbox: number, attendance: number) =>
      makeHealth({
        healthy: false,
        breaches,
        invariants: {
          ...makeHealth().invariants,
          published_without_outbox: outbox,
          attendee_decision_mismatch: attendance,
        },
      });
    const fetchHealth = vi.spyOn(globalThis, 'fetch')
      .mockResolvedValueOnce(new Response(JSON.stringify(snapshot(2, 340))))
      .mockResolvedValueOnce(new Response(JSON.stringify(snapshot(1, 1))));

    render(
      <MemoryRouter>
        <AdminHealthPage />
      </MemoryRouter>,
    );

    expect(await screen.findByText('System is degraded (2 alert thresholds)')).toBeInTheDocument();
    const outboxAlert = within(
      screen.getByText('Published event missing notification outbox').closest<HTMLElement>('[role="alert"]')!,
    );
    const attendanceAlert = within(
      screen.getByText('Attendance status does not match approval decision').closest<HTMLElement>('[role="alert"]')!,
    );

    expect(outboxAlert.getByText('2 outbox records missing for recently published events.')).toBeInTheDocument();
    expect(outboxAlert.getByRole('link', { name: 'Open events list' })).toHaveAttribute('href', '/admin/events');
    expect(attendanceAlert.getByText('340 records with mismatched status.')).toBeInTheDocument();
    expect(attendanceAlert.getByRole('link', { name: 'View registrations' })).toHaveAttribute('href', '/admin/registrations');

    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }));

    expect(await outboxAlert.findByText('1 outbox record missing for recently published events.')).toBeInTheDocument();
    expect(attendanceAlert.getByText('1 record with mismatched status.')).toBeInTheDocument();
    expect(screen.getByText('System is degraded (2 alert thresholds)')).toBeInTheDocument();
    expect(fetchHealth).toHaveBeenCalledTimes(2);
  });

  it('renders AdminAuditLogsPage with URL-synced filters, live target links, and deleted draft text', async () => {
    setCsrfToken('csrf-admin');
    const requestedUrls: string[] = [];

    const logs: AdminAuditLogView[] = [
      makeAuditLog(),
      makeAuditLog({
        id: '018f0000-0000-7000-8000-000000000100',
        action: 'event.draft_deleted',
        actor: {
          id: '11111111-1111-4111-8111-111111111111',
          name: 'Quản trị viên A',
        },
        target: {
          type: 'event',
          id: '55555555-5555-4555-8555-555555555555',
          display_name: 'Sự kiện nháp đã xóa',
          exists: false,
        },
        metadata: { title: 'Sự kiện nháp đã xóa' },
        created_at: '2026-11-17T15:00:00Z',
      }),
      makeAuditLog({
        id: '018f0000-0000-7000-8000-000000000101',
        action: 'event.deleted',
        actor: {
          id: '11111111-1111-4111-8111-111111111111',
          name: 'Quản trị viên A',
        },
        target: {
          type: 'event',
          id: '66666666-6666-4666-8666-666666666666',
          display_name: 'Published Summit',
          exists: false,
        },
        metadata: { title: 'Published Summit', previous_status: 'published' },
        created_at: '2026-11-17T16:00:00Z',
      }),
    ];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = typeof input === 'string' ? input : input.toString();
      requestedUrls.push(url);
      if (url.startsWith('/api/v1/admin/audit-logs')) {
        return new Response(
          JSON.stringify({
            data: logs,
            meta: { page: 1, page_size: 25, total_pages: 1, total_items: 3 },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/audit-logs']}>
        <Routes>
          <Route
            path="/admin/audit-logs"
            element={
              <>
                <LocationProbe />
                <AdminAuditLogsPage />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Nguyễn Văn B — Rust Meetup')).toBeInTheDocument();

    const applicantId = '44444444-4444-4444-8444-444444444444';
    expect(screen.getByRole('link', { name: 'Nguyễn Văn B — Rust Meetup' })).toHaveAttribute('href', `/admin/users/${applicantId}`);
    const auditDetails = screen.getByText('Diễn giả khách mời bổ sung').closest('details');
    expect(auditDetails).toBeInTheDocument();
    expect(auditDetails).not.toHaveAttribute('open');
    fireEvent.click(within(auditDetails!).getByText('Details'));
    expect(within(auditDetails!).getByRole('link', { name: applicantId })).toHaveAttribute('href', `/admin/users/${applicantId}`);

    // Live registration target is linked
    const liveLink = screen.getByRole('link', { name: 'Open registration' });
    expect(liveLink).toHaveAttribute(
      'href',
      '/admin/registrations/22222222-2222-4222-8222-222222222222',
    );

    // Deleted draft and removed published event targets are plain text (not linked) with badges
    expect(screen.queryByRole('link', { name: 'Sự kiện nháp đã xóa' })).toBeNull();
    expect(screen.getAllByText('Sự kiện nháp đã xóa').length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText('Draft deleted')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Published Summit' })).toBeNull();
    expect(screen.getAllByText('Published Summit').length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText('Event removed').length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText('Removed')).toBeInTheDocument();
    expect(screen.getByText('Published')).toBeInTheDocument();

    const actions = within(screen.getByLabelText('Filter by action')).getAllByRole('option');
    // 39 base actions (including the multi-account pair) plus "All actions"; ADR-057 adds
    // policy.feature_switch_updated for every admin.
    expect(actions).toHaveLength(41);
    expect(actions).toContainEqual(expect.objectContaining({ value: 'check_in.recorded', textContent: 'Check-in recorded' }));
    expect(actions).toContainEqual(expect.objectContaining({ value: 'check_in.offline_discarded', textContent: 'Offline check-ins discarded' }));
    expect(actions).toContainEqual(expect.objectContaining({ value: 'policy.realtime_feature_flags_updated', textContent: 'Realtime feature flags updated' }));
    expect(actions).toContainEqual(expect.objectContaining({ value: 'policy.multi_account_updated', textContent: 'Multi-account setting updated' }));
    expect(actions).toContainEqual(expect.objectContaining({ value: 'topic_request.moderated', textContent: 'Topic request moderated' }));
    expect(actions).toContainEqual(expect.objectContaining({ value: 'topic_request.merged', textContent: 'Topic request merged' }));
    expect(actions).toContainEqual(expect.objectContaining({ value: 'lucky_draw.executed', textContent: 'Lucky draw executed' }));
    expect(actions).toContainEqual(expect.objectContaining({ value: 'venue_map.updated', textContent: 'Venue map updated' }));
    expect(actions).toContainEqual(expect.objectContaining({ value: 'chatops.endpoint_created', textContent: 'ChatOps webhook created' }));

    const filters = within(screen.getByRole('region', { name: 'Filters' }));
    const apply = filters.getByRole('button', { name: 'Apply filters' });
    expect(apply).toHaveClass('whitespace-nowrap', 'md:h-control-md');
    expect(apply.parentElement).toHaveClass('[&>*]:self-end', 'md:grid-cols-4');
    expect(apply.parentElement).not.toHaveClass('items-end');

    const action = filters.getByRole('combobox', { name: 'Filter by action' });
    const targetType = filters.getByRole('combobox', { name: 'Filter by target type' });
    const admin = filters.getByRole('textbox', { name: 'Admin' });
    const target = filters.getByRole('textbox', { name: 'Target' });
    const from = filters.getByLabelText('From');
    const to = filters.getByLabelText('To');

    for (const control of [action, targetType, admin, target, from, to]) {
      expect(control).toHaveClass('h-control-lg', 'md:h-control-md', 'py-0');
      expect(control.parentElement?.parentElement).toBe(apply.parentElement);
      expect(control.previousElementSibling).toHaveAttribute('for', control.id);
    }
    expect(admin).toHaveAttribute('placeholder', 'UUID');
    expect(target).toHaveAttribute('placeholder', 'UUID');

    // Sync filters with URL
    fireEvent.change(action, {
      target: { value: 'event.cancelled' },
    });
    fireEvent.change(targetType, {
      target: { value: 'registration' },
    });
    fireEvent.change(admin, {
      target: { value: '11111111-1111-4111-8111-111111111111' },
    });
    fireEvent.change(target, {
      target: { value: '22222222-2222-4222-8222-222222222222' },
    });
    fireEvent.change(from, {
      target: { value: '2026-11-17T08:00' },
    });
    fireEvent.change(to, {
      target: { value: '2026-11-17T18:00' },
    });
    fireEvent.click(apply);

    await waitFor(() => {
      const last = requestedUrls[requestedUrls.length - 1];
      expect(last).toContain('action=event.cancelled');
      expect(last).toContain('target_type=registration');
      expect(last).toContain('actor_id=11111111-1111-4111-8111-111111111111');
      expect(last).toContain('target_id=22222222-2222-4222-8222-222222222222');
      expect(last).toContain('from=');
      expect(last).toContain('to=');
    });

    const locSearch = screen.getByTestId('location-search').textContent || '';
    expect(locSearch).toContain('action=event.cancelled');
    expect(locSearch).toContain('target_type=registration');

    // Clear filters
    const clear = filters.getByRole('button', { name: 'Clear filters' });
    expect(clear).toHaveClass('whitespace-nowrap', 'xl:col-start-7');
    expect(apply.nextElementSibling).toBe(clear);
    fireEvent.click(clear);
    await waitFor(() => {
      expect(screen.getByTestId('location-search').textContent).toBe('');
    });
    expect(container.querySelector('[style]')).toBeNull();
  });

  it('looks up duplicate admin names and applies only the chosen UUID, with manual fallback', async () => {
    const first = makeAuditLog().actor.id;
    const second = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
    const audit = vi.fn<(params: URLSearchParams) => Response>(() => Response.json({ data: [], meta: {
      page: 1, page_size: 25, total_pages: 0, total_items: 0,
    } }));
    const lookup = vi.fn<(params: URLSearchParams) => Response>(() => Response.json({ data: [
      { id: first, name: 'Sam Nguyen', email: 'first@example.com' },
      { id: second, name: 'Sam Nguyen', email: 'second@example.com' },
    ] }));
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'http://localhost');
      if (url.pathname === '/api/v1/me') {
        return Response.json({ id: first, name: 'Admin', role: 'admin', status: 'active' });
      }
      if (url.pathname === '/api/v1/admin/users') return lookup(url.searchParams);
      if (url.pathname === '/api/v1/admin/audit-logs') return audit(url.searchParams);
      return Response.json({}, { status: 404 });
    });
    const user = userEvent.setup();
    render(
      <MemoryRouter initialEntries={['/admin/audit-logs?page=2']}>
        <AuthProvider><AdminAuditLogsPage /></AuthProvider>
      </MemoryRouter>,
    );
    await screen.findByText('No matching audit log entries');
    expect(audit.mock.lastCall?.[0].get('page')).toBe('2');
    expect(lookup).not.toHaveBeenCalled();
    await user.click(await screen.findByText('Find an admin by name'));
    const name = screen.getByRole('searchbox', { name: 'Admin name' });
    await user.type(name, 'Sam{Enter}');
    expect(lookup.mock.lastCall?.[0].get('q')).toBe('Sam');
    expect(lookup.mock.lastCall?.[0].get('role')).toBe('admin');
    expect(audit.mock.lastCall?.[0].get('actor_id')).toBeNull();
    expect(await screen.findByRole('button', { name: /first@example.com/ })).toBeVisible();
    await user.click(screen.getByRole('button', { name: /second@example.com/ }));
    await waitFor(() => expect(audit.mock.lastCall?.[0].get('actor_id')).toBe(second));
    expect(audit.mock.lastCall?.[0].get('page')).toBe('1');
    expect(screen.getByText('1 filter applied')).toBeVisible();

    lookup.mockImplementationOnce(() => Response.json({ code: 'forbidden' }, { status: 403 }));
    await user.clear(name);
    await user.type(name, 'Sam{Enter}');
    expect(await screen.findByText(/Name lookup is unavailable/)).toBeVisible();
    const uuid = screen.getByRole('textbox', { name: 'Admin' });
    await user.clear(uuid);
    await user.type(uuid, first + '{Enter}');
    await waitFor(() => expect(audit.mock.lastCall?.[0].get('actor_id')).toBe(first));

    audit.mockImplementationOnce(() => Response.json({}, { status: 400 }));
    await user.click(within(screen.getByRole('region', { name: 'Filters' })).getByRole('button', { name: 'Clear filters' }));
    await user.click(await screen.findByRole('button', { name: 'Try again' }));
    await screen.findByText('No matching audit log entries');
    expect(audit.mock.lastCall?.[0].get('actor_id')).toBeNull();
    expect(screen.getByText('0 filters applied')).toBeVisible();
  });

  it('clears old audit links on a slow page failure and retries without losing the filters', async () => {
    let fail: (response: Response) => void = () => {};
    const delayedFailure = new Promise<Response>((resolve) => { fail = resolve; });
    let failPageTwo = true;
    const list = vi.fn(async (params: URLSearchParams) => {
      const page = Number(params.get('page'));
      if (page === 2 && failPageTwo) {
        failPageTwo = false;
        return delayedFailure;
      }
      const row = makeAuditLog({ target: { ...makeAuditLog().target, display_name: 'Audit page ' + page } });
      return Response.json({ data: [row], meta: { page, page_size: 25, total_pages: 2, total_items: 26 } });
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) =>
      list(new URL(String(input), 'http://localhost').searchParams));
    const router = createMemoryRouter([{
      path: '/admin/audit-logs', element: <AdminAuditLogsPage />,
    }], { initialEntries: ['/admin/audit-logs?action=event.cancelled'] });
    const user = userEvent.setup();
    render(<RouterProvider router={router} />);
    expect(await screen.findByRole('link', { name: 'Audit page 1' })).toBeVisible();
    const [, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
    const heading = screen.getByRole('heading', { name: 'Audit log' });
    await user.click(within(bottom).getByRole('button', { name: 'Next' }));
    expect(screen.getByRole('group', { name: 'Top pagination, page 2 of 2' })).toHaveFocus();
    expect(await screen.findByText('Loading audit log...')).toBeVisible();
    expect(screen.queryByRole('link', { name: 'Audit page 1' })).not.toBeInTheDocument();
    await act(() => fail(Response.json({}, { status: 400 })));
    const retry = await screen.findByRole('button', { name: 'Try again' });
    expect(screen.queryByRole('link', { name: 'Audit page 1' })).not.toBeInTheDocument();
    await user.click(retry);
    expect(heading).toHaveFocus();
    expect(await screen.findByRole('link', { name: 'Audit page 2' })).toBeVisible();
    expect(list.mock.lastCall?.[0].get('action')).toBe('event.cancelled');
    expect(list.mock.lastCall?.[0].get('page')).toBe('2');

    await act(() => router.navigate(-1));
    expect(await screen.findByRole('link', { name: 'Audit page 1' })).toBeVisible();
    expect(screen.getByRole('combobox', { name: 'Filter by action' })).toHaveValue('event.cancelled');
  });

  it('keeps mobile audit filters and metadata closed and puts pagination before the results', async () => {
    vi.stubGlobal('matchMedia', vi.fn().mockReturnValue({
      matches: true, addEventListener: vi.fn(), removeEventListener: vi.fn(),
    }));
    const requested: string[] = [];
    const user = makeAuditLog({
      id: 'second-audit-record',
      target: { type: 'user', id: 'target-user', display_name: 'Target User', exists: true },
      metadata: {},
    });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      requested.push(String(input));
      const page = Number(new URL(String(input), 'https://example.test').searchParams.get('page') ?? 1);
      return new Response(JSON.stringify({
        data: [makeAuditLog(), user],
        meta: { page, page_size: 25, total_pages: 2, total_items: 26 },
      }));
    });
    render(<MemoryRouter><AdminAuditLogsPage /></MemoryRouter>);

    const target = await screen.findByRole('link', { name: 'Target User' });
    expect(target).toHaveAttribute('href', '/admin/users/target-user');
    expect(screen.getAllByRole('link', { name: 'Quản trị viên A' })[0]).toHaveAttribute(
      'href', '/admin/users/11111111-1111-4111-8111-111111111111',
    );
    const filters = screen.getByText('Filters');
    expect(filters.closest('details')).not.toHaveAttribute('open');
    fireEvent.click(filters);
    expect(filters.closest('details')).toHaveAttribute('open');
    expect(screen.getByLabelText('Filter by action')).toBeInTheDocument();
    const [top, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(top.compareDocumentPosition(target) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bottom.compareDocumentPosition(target) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    expect(screen.getByText('Details').closest('details')).not.toHaveAttribute('open');
    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    await waitFor(() => expect(top.parentElement).toHaveFocus());
    await waitFor(() => expect(requested.at(-1)).toContain('page=2'));
  });

  it('labels the multi-account setting change and discarded offline check-ins', async () => {
    const logs: AdminAuditLogView[] = [
      makeAuditLog({
        id: 'multi-account-audit',
        action: 'policy.multi_account_updated',
        target: { type: 'policy', id: '00000000-0000-0000-0000-000000000003', display_name: 'Multi-account policy', exists: true },
        metadata: { old_value: false, new_value: true },
      }),
      makeAuditLog({
        id: 'offline-discard-audit',
        action: 'check_in.offline_discarded',
        target: { type: 'event', id: '33333333-3333-4333-8333-333333333333', display_name: 'Rust Meetup', exists: true },
        metadata: { count: 3 },
      }),
    ];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () =>
      Response.json({ data: logs, meta: { page: 1, page_size: 25, total_pages: 1, total_items: 2 } }),
    );
    render(<MemoryRouter><AdminAuditLogsPage /></MemoryRouter>);

    expect((await screen.findAllByText('Multi-account setting updated')).length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText('Offline check-ins discarded').length).toBeGreaterThanOrEqual(1);
    const policyRow = screen.getByText('Change').closest('details');
    expect(policyRow).not.toBeNull();
    fireEvent.click(within(policyRow!).getByText('Details'));
    expect(within(policyRow!).getByText('Off → On')).toBeInTheDocument();
    expect(within(policyRow!).queryByText('new_value')).toBeNull();
  });
});
