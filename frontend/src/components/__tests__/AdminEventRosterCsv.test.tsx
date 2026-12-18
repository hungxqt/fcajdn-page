import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { Link, MemoryRouter, Route, Routes } from 'react-router-dom';
import userEvent from '@testing-library/user-event';
import { AuthProvider } from '../../context/AuthContext';
import { RealtimeProvider } from '../../context/RealtimeContext';
import { eventStreamManager } from '../../lib/eventStream';
import * as realtimeApi from '../../lib/realtimeApi';
import * as adminAuth from '../admin/useSafeAuthUser';
import { AdminEventDetailPage } from '../../pages/admin/AdminEventDetailPage';
import { AdminUserDetailPage } from '../../pages/admin/AdminUserDetailPage';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { AdminUserDetailView, EventView, UserView } from '../../types/api';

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
    live_engagement_enabled: true,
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

class RosterEventSource extends EventTarget {
  static latest: RosterEventSource | undefined;
  readyState = 1;
  close = vi.fn();

  constructor() {
    super();
    RosterEventSource.latest = this;
  }

  invalidate(module = 'realtime.review_queue', topic = 'event:ev-roster-1:registrations') {
    this.dispatchEvent(new MessageEvent('invalidate', {
      data: JSON.stringify({
        event_id: `message-${module}`,
        module,
        topic,
        version: 42,
        timestamp: '2027-04-01T10:00:00Z',
      }),
    }));
  }
}

const origin = 'http://localhost';
const rosterEvent = makeEvent();
const nextEvent = { ...rosterEvent, id: 'ev-roster-2', title: 'Next event' };
const exportName = /^Export filtered CSV/;
const dialogName = 'Export filtered registrations';

function deferredResponse() {
  let resolve!: (response: Response) => void;
  const promise = new Promise<Response>((finish) => { resolve = finish; });
  return { promise, resolve };
}

function listResponse(url: URL, total = 27) {
  const page = Number(url.searchParams.get('page'));
  return jsonResponse({
    data: Array.from({ length: Math.max(0, Math.min(10, total - (page - 1) * 10)) }, (_, index) => ({
      id: `registration-${page}-${index}`,
      status: url.searchParams.get('status'),
      attendee: { id: `attendee-${page}-${index}`, name: `Attendee ${page}-${index}` },
    })),
    summary: { pending: 7, registered: 64, checked_in: 5, stale_pending_count: 7, capacity: 100 },
    meta: { page, page_size: 10, total_items: total, total_pages: Math.ceil(total / 10) },
  });
}

function csvResponse(filename = 'event-ev-roster-1-registrations.csv') {
  return new Response('\uFEFFname,email\r\nAn,an@example.com\r\n', {
    headers: {
      'Content-Type': 'text/csv; charset=utf-8',
      'Content-Disposition': `attachment; filename="${filename}"`,
    },
  });
}

function mockEventDetailFetch({
  download = vi.fn(async () => csvResponse()),
  list = (url: URL) => listResponse(url),
  staffRole,
}: {
  download?: (input: URL, init?: RequestInit) => Promise<Response>;
  list?: (url: URL) => Promise<Response>;
  staffRole?: 'co_organizer' | 'check_in_staff';
} = {}) {
  const queries: URL[] = [];
  const csvCalls: { url: URL; init?: RequestInit }[] = [];

  vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
    const url = new URL(String(input), origin);
    const path = url.pathname;
    if (path.endsWith('/registrations.csv') || path.endsWith('/roster.csv')) {
      csvCalls.push({ url, init });
      return download(url, init);
    }
    if (path.endsWith('/registrations')) {
      queries.push(url);
      return list(url);
    }
    if (path.endsWith(`/events/${rosterEvent.id}`)) {
      return jsonResponse(staffRole ? { ...rosterEvent, viewer: { staff_role: staffRole } } : rosterEvent);
    }
    if (path.endsWith(`/events/${nextEvent.id}`)) return jsonResponse(nextEvent);
    if (path.endsWith('/notification-summary')) {
      return jsonResponse({
        event_id: path.split('/').at(-2),
        outbox_status: 'processed',
        total: 10,
        pending: 0,
        sending: 0,
        sent: 10,
        failed: 0,
        skipped: 0,
      });
    }
    return jsonResponse({ data: [], meta: { page: 1, page_size: 10, total_items: 0, total_pages: 0 } });
  });
  return { queries, csvCalls };
}

function renderRoster(realtime = false) {
  const route = (
    <MemoryRouter initialEntries={[`/admin/events/${rosterEvent.id}`]}>
      <Link to={`/admin/events/${nextEvent.id}`}>Open next event</Link>
      <Routes>
        <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
      </Routes>
    </MemoryRouter>
  );
  return render(realtime ? <RealtimeProvider>{route}</RealtimeProvider> : route);
}

function watchDownloads() {
  const create = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:roster-csv');
  const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
  const filenames: string[] = [];
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
    filenames.push(this.download);
  });
  return { create, revoke, filenames };
}

function openExport() {
  fireEvent.click(screen.getByRole('button', { name: exportName }));
  return screen.getByRole('dialog', { name: dialogName });
}

function enableRealtime() {
  vi.stubGlobal('EventSource', RosterEventSource);
  vi.spyOn(realtimeApi, 'getPublicRealtimeConfig').mockResolvedValue({
    enabled: true,
    version: 1,
    modules: { 'realtime.review_queue': true, 'realtime.checkin': true },
  });
}

describe('Filtered attendee CSV export', () => {
  beforeEach(() => {
    setCsrfToken('admin-csrf-token');
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue({ role: 'admin' } as UserView);
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    eventStreamManager.reset();
    RosterEventSource.latest = undefined;
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('counts all pages, confirms one download on page two, and cleans up the attachment', async () => {
    const file = deferredResponse();
    const { csvCalls, queries } = mockEventDetailFetch({ download: () => file.promise });
    const { create, revoke, filenames } = watchDownloads();
    const { container } = renderRoster();

    await screen.findByRole('button', { name: 'Export filtered CSV (27)' });
    expect(screen.getAllByRole('link', { name: /^Attendee 1-/ })).toHaveLength(10);
    expect(container.querySelector('[style]')).toBeNull();
    expect(screen.getByRole('link', { name: /View audit log/i })).toHaveAttribute(
      'href', '/admin/audit-logs?target_type=event&target_id=ev-roster-1',
    );

    fireEvent.click(screen.getAllByRole('button', { name: 'Next' })[0]!);
    await screen.findByRole('link', { name: 'Attendee 2-0' });
    expect(queries.at(-1)?.searchParams.get('page')).toBe('2');
    const dialog = openExport();
    expect(dialog).toHaveAccessibleDescription('Download 27 matching registrations across all pages.');
    expect(within(dialog).getByText('Approved')).toBeVisible();
    expect(csvCalls).toHaveLength(0);
    const confirm = within(dialog).getByRole('button', { name: 'Download CSV' });
    fireEvent.click(confirm);
    fireEvent.click(confirm);
    expect(confirm).toBeDisabled();
    expect(csvCalls).toHaveLength(1);
    const { url, init } = csvCalls[0]!;
    expect(url.pathname).toBe('/api/v1/admin/events/ev-roster-1/registrations.csv');
    expect(Object.fromEntries(url.searchParams)).toEqual({
      status: 'registered', sort: '-applied_at', expected_count: '27',
    });
    expect(init?.method).toBe('GET');
    expect(init?.credentials).toBe('include');
    expect(new Headers(init?.headers).get('Authorization')).toBeNull();
    expect(new Headers(init?.headers).get('Accept')).toContain('text/csv');

    await act(async () => file.resolve(csvResponse('server-provided-filename.csv')));
    expect(screen.queryByRole('dialog', { name: dialogName })).not.toBeInTheDocument();
    expect(create).toHaveBeenCalledTimes(1);
    expect(filenames).toEqual(['server-provided-filename.csv']);
    await waitFor(() => expect(revoke).toHaveBeenCalledWith('blob:roster-csv'));
    expect(screen.getByRole('button', { name: exportName })).toHaveFocus();
  });

  it('traps keyboard focus and restores the trigger on Escape and Cancel', async () => {
    const { csvCalls } = mockEventDetailFetch();
    renderRoster();
    const user = userEvent.setup();
    const trigger = await screen.findByRole('button', { name: 'Export filtered CSV (27)' });
    trigger.focus();
    await user.keyboard('{Enter}');
    const dialog = screen.getByRole('dialog', { name: dialogName });
    const cancel = within(dialog).getByRole('button', { name: 'Cancel' });
    const download = within(dialog).getByRole('button', { name: 'Download CSV' });
    expect(cancel).toHaveFocus();
    await user.tab({ shift: true });
    expect(download).toHaveFocus();
    await user.tab();
    expect(cancel).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(dialog).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
    await user.keyboard('{Enter}');
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(trigger).toHaveFocus();
    expect(csvCalls).toHaveLength(0);
  });

  it.each([
    ['pending', '', 'pending', true, 'Pending review'],
    ['rejected', '', 'rejected', false, 'Rejected'],
    ['revoked', '', 'revoked', false, 'Revoked'],
    ['registered', 'confirmed', 'registered', false, 'Approved'],
    ['registered', 'pending', 'registered', false, 'Approved'],
    ['registered', 'released', 'cancelled', false, 'Canceled'],
    ['registered', 'auto_released', 'cancelled', false, 'Canceled'],
    ['registered', 'not_requested', 'registered', false, 'Approved'],
  ])('uses the same filters for status %s, RSVP %s, and resulting status %s', async (
    status, reconfirmation, expectedStatus, stale, label,
  ) => {
    const { csvCalls, queries } = mockEventDetailFetch();
    watchDownloads();
    renderRoster();
    await screen.findByRole('button', { name: 'Export filtered CSV (27)' });
    fireEvent.change(screen.getByLabelText('Status'), { target: { value: status } });
    fireEvent.change(screen.getByLabelText('Reconfirmation'), { target: { value: reconfirmation } });
    if (stale) fireEvent.click(within(screen.getByRole('region', { name: 'Filters' })).getByRole('button', { name: 'Pending > 48h' }));
    fireEvent.change(screen.getByLabelText('Sort by'), { target: { value: 'applied_at' } });
    const search = screen.getByRole('searchbox', { name: /Search attendees/i });
    fireEvent.change(search, { target: { value: 'M' } });
    expect(screen.getByRole('button', { name: exportName })).toBeDisabled();
    fireEvent.change(search, { target: { value: ' Minh ' } });
    expect(screen.getByRole('button', { name: exportName })).toBeDisabled();
    expect(queries.some((url) => url.searchParams.has('q'))).toBe(false);
    await screen.findByRole('button', { name: 'Export filtered CSV (27)' });

    const dialog = openExport();
    expect(within(dialog).getByText(label)).toBeVisible();
    expect(within(dialog).getByText('Minh')).toBeVisible();
    expect(within(dialog).getByText('Oldest first')).toBeVisible();
    if (reconfirmation === 'confirmed') expect(within(dialog).getByText('Seat confirmed')).toBeVisible();
    if (stale) expect(within(dialog).getByText('Pending > 48h')).toBeVisible();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Download CSV' }));
    const listQuery = Object.fromEntries(queries.at(-1)!.searchParams);
    expect(listQuery).toEqual({
      status: expectedStatus,
      ...(reconfirmation ? { reconfirmation_status: reconfirmation } : {}),
      ...(stale ? { stale_hours: '48' } : {}),
      q: 'Minh', sort: 'applied_at', page: '1', page_size: '10',
    });
    const { page, page_size: pageSize, ...appliedFilters } = listQuery;
    expect([page, pageSize]).toEqual(['1', '10']);
    expect(Object.fromEntries(csvCalls[0]!.url.searchParams)).toEqual({
      ...appliedFilters, expected_count: '27',
    });
    await waitFor(() => expect(dialog).not.toBeInTheDocument());
  });

  it('disables export while loading, with zero matches, and after a list error', async () => {
    const pending = deferredResponse();
    const { csvCalls } = mockEventDetailFetch({
      list: (url) => {
        if (url.searchParams.get('status') === 'revoked') return jsonResponse({ error: 'forbidden' }, 403);
        if (url.searchParams.get('status') === 'pending') return listResponse(url, 0);
        return pending.promise;
      },
    });
    renderRoster();
    const trigger = await screen.findByRole('button', { name: exportName });
    expect(trigger).toBeDisabled();
    await act(async () => {
      pending.resolve(await listResponse(new URL('/registrations?page=1&status=registered', origin)));
    });
    expect(trigger).toBeEnabled();
    fireEvent.change(screen.getByLabelText('Status'), { target: { value: 'pending' } });
    expect(trigger).toBeDisabled();
    expect(await screen.findByRole('button', { name: 'Export filtered CSV (0)' })).toBeDisabled();
    fireEvent.change(screen.getByLabelText('Status'), { target: { value: 'revoked' } });
    expect(await screen.findByText('Could not load attendees')).toBeVisible();
    expect(trigger).toBeDisabled();
    fireEvent.click(trigger);
    expect(csvCalls).toHaveLength(0);
  });

  it('refreshes the count on 409 and requires a new confirmation', async () => {
    let total = 27;
    const { csvCalls, queries } = mockEventDetailFetch({
      list: (url) => listResponse(url, total),
      download: (url) => {
        if (url.searchParams.get('expected_count') === '27') {
          total = 28;
          return jsonResponse({
            error: 'export_count_changed',
            description: 'The number of matching registrations has changed.',
          }, 409);
        }
        return Promise.resolve(csvResponse());
      },
    });
    const { create } = watchDownloads();
    renderRoster();
    await screen.findByRole('button', { name: 'Export filtered CSV (27)' });
    fireEvent.click(screen.getAllByRole('button', { name: 'Next' })[0]!);
    await screen.findByRole('link', { name: 'Attendee 2-0' });
    fireEvent.click(within(openExport()).getByRole('button', { name: 'Download CSV' }));

    expect(await screen.findByRole('alert')).toHaveTextContent(/matching registrations has changed.*confirm the export again/i);
    expect(await screen.findByRole('button', { name: 'Export filtered CSV (28)' })).toBeEnabled();
    expect(screen.queryByRole('dialog', { name: dialogName })).not.toBeInTheDocument();
    expect(queries.at(-1)?.searchParams.get('page')).toBe('2');
    expect(create).not.toHaveBeenCalled();
    expect(csvCalls).toHaveLength(1);

    const refreshed = openExport();
    expect(refreshed).toHaveAccessibleDescription('Download 28 matching registrations across all pages.');
    expect(csvCalls).toHaveLength(1);
    fireEvent.click(within(refreshed).getByRole('button', { name: 'Download CSV' }));
    await waitFor(() => expect(create).toHaveBeenCalledTimes(1));
    expect(csvCalls.map(({ url }) => url.searchParams.get('expected_count'))).toEqual(['27', '28']);
  });

  it('handles download errors without creating a Blob and preserves manual email access', async () => {
    mockEventDetailFetch({ download: () => jsonResponse({ error: 'service_unavailable' }, 503) });
    const { create } = watchDownloads();
    renderRoster();
    await screen.findByRole('button', { name: 'Export filtered CSV (27)' });
    fireEvent.click(within(openExport()).getByRole('button', { name: 'Download CSV' }));
    expect(await screen.findByText(/The service is temporarily unavailable/i)).toBeVisible();
    expect(create).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: exportName })).toBeEnabled();

    fireEvent.click(screen.getByRole('tab', { name: /Email log/i }));
    fireEvent.click(screen.getByRole('button', { name: /Send email manually/i }));
    expect(await screen.findByRole('dialog', { name: /Send and test emails manually/i })).toHaveTextContent(rosterEvent.title);
  });

  it.each([undefined, 'co_organizer', 'check_in_staff'] as const)('hides export for viewers without an explicit admin role (%s)', async (staffRole) => {
    vi.mocked(adminAuth.useSafeAuthUser).mockReturnValue(staffRole ? { role: 'user' } as UserView : null);
    mockEventDetailFetch({ staffRole });
    renderRoster();
    await screen.findByRole('heading', { name: rosterEvent.title });
    expect(screen.queryByRole('button', { name: exportName })).not.toBeInTheDocument();
  });

  it('invalidates confirmation on the realtime count change while retaining the active page', async () => {
    let total = 27;
    const { csvCalls, queries } = mockEventDetailFetch({ list: (url) => listResponse(url, total) });
    enableRealtime();
    renderRoster(true);
    await screen.findByRole('button', { name: 'Export filtered CSV (27)' });
    await waitFor(() => expect(RosterEventSource.latest).toBeDefined());
    fireEvent.click(screen.getAllByRole('button', { name: 'Next' })[0]!);
    await screen.findByRole('link', { name: 'Attendee 2-0' });
    const dialog = openExport();
    const before = queries.length;
    total = 28;
    act(() => {
      RosterEventSource.latest!.invalidate();
      RosterEventSource.latest!.invalidate('realtime.checkin', 'event:ev-roster-1:checkins');
    });
    expect(await screen.findByRole('button', { name: 'Export filtered CSV (28)' })).toBeEnabled();
    expect(dialog).not.toBeInTheDocument();
    expect(queries).toHaveLength(before + 1);
    expect(queries.at(-1)?.searchParams.get('page')).toBe('2');
    expect(csvCalls).toHaveLength(0);
  });

  it('ignores late realtime responses after switching filters and events', async () => {
    const staleFilter = deferredResponse();
    const staleEvent = deferredResponse();
    let holdRegistered = false;
    let holdPending = false;
    const { csvCalls, queries } = mockEventDetailFetch({
      list: (url) => {
        if (url.pathname.includes(nextEvent.id)) return listResponse(url, 12);
        const pending = url.searchParams.get('status') === 'pending';
        if (pending && holdPending) return staleEvent.promise;
        if (!pending && holdRegistered) return staleFilter.promise;
        return listResponse(url, pending ? 17 : 27);
      },
    });
    enableRealtime();
    renderRoster(true);
    await screen.findByRole('button', { name: 'Export filtered CSV (27)' });
    await waitFor(() => expect(RosterEventSource.latest).toBeDefined());
    openExport();
    holdRegistered = true;
    const before = queries.length;
    act(() => RosterEventSource.latest!.invalidate());
    await waitFor(() => expect(queries).toHaveLength(before + 1));

    fireEvent.change(screen.getByLabelText('Status'), { target: { value: 'pending' } });
    await screen.findByRole('button', { name: 'Export filtered CSV (17)' });
    expect(screen.queryByRole('dialog', { name: dialogName })).not.toBeInTheDocument();
    await act(async () => staleFilter.resolve(await listResponse(queries[before]!, 80)));
    expect(screen.getByRole('button', { name: 'Export filtered CSV (17)' })).toBeEnabled();
    openExport();
    holdPending = true;
    const beforeNavigation = queries.length;
    act(() => RosterEventSource.latest!.invalidate());
    await waitFor(() => expect(queries).toHaveLength(beforeNavigation + 1));
    fireEvent.click(screen.getByRole('link', { name: 'Open next event' }));
    const newTrigger = await screen.findByRole('button', { name: 'Export filtered CSV (12)' });
    await act(async () => staleEvent.resolve(await listResponse(queries[beforeNavigation]!, 90)));
    expect(newTrigger).toBeEnabled();
    expect(newTrigger).toHaveTextContent('Export filtered CSV (12)');
    expect(screen.queryByRole('dialog', { name: dialogName })).not.toBeInTheDocument();
    expect(csvCalls).toHaveLength(0);
  });

  it.each(['cancel', 'navigate', 'unmount'])('aborts an in-flight download on %s', async (action) => {
    const { csvCalls } = mockEventDetailFetch({
      download: (_, init) => new Promise<Response>((_, reject) => {
        init?.signal?.addEventListener('abort', () => reject(init.signal?.reason), { once: true });
      }),
    });
    const { create } = watchDownloads();
    const page = renderRoster();
    await screen.findByRole('button', { name: 'Export filtered CSV (27)' });
    const dialog = openExport();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Download CSV' }));
    expect(csvCalls[0]!.init?.signal?.aborted).toBe(false);

    if (action === 'cancel') fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    else if (action === 'navigate') fireEvent.click(screen.getByRole('link', { name: 'Open next event' }));
    else page.unmount();

    expect(csvCalls[0]!.init?.signal?.aborted).toBe(true);
    expect(dialog).not.toBeInTheDocument();
    expect(create).not.toHaveBeenCalled();
    if (action === 'navigate') await screen.findByRole('button', { name: 'Export filtered CSV (27)' });
    if (action === 'cancel') expect(screen.getByRole('button', { name: exportName })).toBeEnabled();
  });
});

describe('AdminUserDetailPage Wave 2 integrations', () => {
  afterEach(() => {
    clearCsrfToken();
    vi.restoreAllMocks();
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
