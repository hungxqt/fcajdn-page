import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { Link, MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import type { EventStatus, EventView, UserView } from '../../types/api';
import AdminLayout from '../../components/layout/admin/AdminLayout';
import { AdminEventDetailPage } from './AdminEventDetailPage';
import * as adminAuth from '../../components/admin/useSafeAuthUser';

function PathEcho() {
  const loc = useLocation();
  return <div data-testid="path-echo">{loc.pathname}</div>;
}

async function expectPairedPagination(row: HTMLElement, findNextRow: () => Promise<HTMLElement>) {
  const pagers = screen.getAllByRole('navigation', { name: 'Pagination' });
  expect(pagers).toHaveLength(2);
  const [top, bottom] = pagers;
  expect(top.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(row.compareDocumentPosition(bottom) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(top).toHaveTextContent(bottom.textContent ?? '');
  const focusTarget = screen.getByRole('group', { name: /^Top pagination, page 1 of / });
  const scrollIntoView = vi.fn();
  Object.defineProperty(focusTarget, 'scrollIntoView', { value: scrollIntoView });
  fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
  expect(focusTarget).not.toHaveFocus();
  expect(scrollIntoView).not.toHaveBeenCalled();
  expect(await findNextRow()).toBeInTheDocument();
  expect(focusTarget).toHaveAccessibleName(/^Top pagination, page 2 of /);
  expect(focusTarget).toHaveFocus();
  expect(scrollIntoView).toHaveBeenCalledWith({ block: 'start' });
  return top;
}

function makeEvent(status: EventStatus = 'draft'): EventView {
  return {
    id: 'ev-admin-1',
    title: 'Workshop Kiến Trúc Loco',
    description: 'Chi tiết workshop.',
    selection_criteria_note: null,
    status,
    starts_at: '2027-08-15T02:00:00Z',
    ends_at: '2027-08-15T06:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'Phòng Hội Thảo 2',
      venue_address: 'TP.HCM',
      online_url: null,
    },
    capacity: 80,
    registered_count: 15,
    seats_remaining: 65,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: {
      enabled: true,
      closes_at: null,
      is_open: true,
    },
    speaker_materials_closes_at: null,
    max_speakers: 4,
    approved_speaker_count: 1,
    banner_version: '0',
    banner: null,
    published_at: status === 'draft' ? null : '2027-01-10T00:00:00Z',
    cancelled_at: status === 'cancelled' ? '2027-01-11T00:00:00Z' : null,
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
    created_at: '2027-01-01T00:00:00Z',
    updated_at: '2027-01-05T00:00:00Z',
    viewer: null,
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

describe('AdminEventDetailPage characterization suite', () => {
  beforeEach(() => {
    setCsrfToken('csrf-admin');
  });

  afterEach(() => {
    cleanup();
    clearCsrfToken();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it.each([null, 0, 1, 12])('shows a co-organizer only the pending count from the attendee summary (%s)', async (pending) => {
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue({ role: 'user' } as UserView);
    const ev = { ...makeEvent('published'), viewer: { staff_role: 'co_organizer' } };
    let finishAttendees!: (response: Response) => void;
    const attendeeResponse = new Promise<Response>((resolve) => { finishAttendees = resolve; });
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const path = new URL(String(input), 'https://example.test').pathname;
      if (path === `/api/v1/events/${ev.id}`) return Response.json(ev);
      if (path === `/api/v1/admin/events/${ev.id}/registrations`) return attendeeResponse;
      return Response.json({ data: [], meta: { page: 1, page_size: 10, total_items: 0, total_pages: 1 } });
    });
    render(<MemoryRouter initialEntries={[`/admin/events/${ev.id}`]}><Routes>
      <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
    </Routes></MemoryRouter>);

    const review = await screen.findByRole('link', { name: 'Review applications' });
    expect(review).toHaveAttribute('href', `/admin/registrations?event_id=${ev.id}&status=pending`);
    await waitFor(() => expect(fetchMock.mock.calls.some(([url]) =>
      String(url).includes(`/api/v1/admin/events/${ev.id}/registrations?`),
    )).toBe(true));
    expect(screen.queryByText(/\d+ attendee applications? pending/)).not.toBeInTheDocument();
    await act(async () => {
      finishAttendees(pending === null
        ? Response.json({ error: 'internal_error' }, { status: 500 })
        : Response.json({ data: [], summary: { pending }, meta: { page: 1, page_size: 10, total_items: 0, total_pages: 1 } }));
    });

    if (pending === null) {
      expect(screen.queryByText(/\d+ attendee applications? pending/)).not.toBeInTheDocument();
    } else {
      expect(await screen.findByText(`${pending} attendee ${pending === 1 ? 'application' : 'applications'} pending`)).toBeVisible();
    }
    expect(review).toBeVisible();
  });

  it('hides the pending count and review link for check-in staff without roster access', async () => {
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue({ role: 'user' } as UserView);
    const ev = { ...makeEvent('published'), viewer: { staff_role: 'check_in_staff' } };
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      if (String(input).endsWith(`/api/v1/events/${ev.id}`)) return Response.json(ev);
      return Response.json({ data: [], meta: { page: 1, page_size: 10, total_items: 0, total_pages: 1 } });
    });
    render(<MemoryRouter initialEntries={[`/admin/events/${ev.id}`]}><Routes>
      <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
    </Routes></MemoryRouter>);

    await screen.findByRole('link', { name: /^Check-in$/ });
    expect(screen.queryByText(/\d+ attendee applications? pending/)).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Review applications' })).not.toBeInTheDocument();
    expect(fetchMock.mock.calls.some(([url]) => String(url).includes(`/admin/events/${ev.id}/registrations`))).toBe(false);
  });

  it('uses the admin event count while the roster loads and after a roster error', async () => {
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue({ role: 'admin' } as UserView);
    const ev = { ...makeEvent('published'), pending_application_count: 12 };
    let finishAttendees!: (response: Response) => void;
    const attendeeResponse = new Promise<Response>((resolve) => { finishAttendees = resolve; });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const path = new URL(String(input), 'https://example.test').pathname;
      if (path === `/api/v1/admin/events/${ev.id}`) return Response.json(ev);
      if (path === `/api/v1/admin/events/${ev.id}/registrations`) return attendeeResponse;
      return Response.json({ data: [], meta: { page: 1, page_size: 10, total_items: 0, total_pages: 1 } });
    });
    render(<MemoryRouter initialEntries={[`/admin/events/${ev.id}`]}><Routes>
      <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
    </Routes></MemoryRouter>);

    expect(await screen.findByText('12 attendee applications pending')).toBeVisible();
    await act(async () => { finishAttendees(Response.json({ error: 'internal_error' }, { status: 500 })); });
    expect(screen.getByText('12 attendee applications pending')).toBeVisible();
    expect(screen.getByRole('link', { name: 'Review applications' })).toBeVisible();
  });

  it('renders stats + Check-in link, switches attendees/submissions/notifications tabs, and executes publish & delete-draft modals', async () => {
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue({ role: 'admin' } as UserView);
    let ev = makeEvent('draft');
    let publishCalls = 0;
    let detailCalls = 0;
    let summaryCalls = 0;
    let deleteCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith(`/api/v1/events/${ev.id}`)) return jsonResponse(ev);
      if (url.endsWith(`/api/v1/admin/events/${ev.id}`) && (!init?.method || init.method === 'GET')) {
        detailCalls += 1;
        return jsonResponse(ev);
      }
      if (url.endsWith(`/api/v1/admin/events/${ev.id}/publish`) && init?.method === 'POST') {
        publishCalls += 1;
        ev = makeEvent('published');
        return jsonResponse(ev);
      }
      if (url.endsWith(`/api/v1/admin/events/${ev.id}`) && init?.method === 'DELETE') {
        deleteCalls += 1;
        return Promise.resolve(new Response(null, { status: 204 }));
      }
      if (url.includes('/registrations')) {
        return jsonResponse({
          data: [
            {
              id: 'att-1',
              status: 'registered',
              applied_at: '2027-01-02T00:00:00Z',
              registered_at: '2027-01-03T00:00:00Z',
              attendee: { id: 'u-1', name: 'Phạm Bảo Anh', email: 'baoanh@example.com' },
              application: {
                reason: 'Muốn tìm hiểu kiến trúc Loco.',
                reviewed_by: null,
                reviewed_at: null,
                review_note: null,
              },
            },
          ],
          summary: {
            pending: 3,
            registered: 15,
            checked_in: 4,
            rejected: 0,
            cancelled: 0,
            capacity: 80,
            seats_remaining: 65,
          },
          meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
        });
      }
      if (url.includes('/admin/speaker-submissions')) {
        const page = Number(new URL(url, 'https://example.test').searchParams.get('page'));
        return jsonResponse({
          data: [
            {
              id: 'sub-ev-1',
              topic_title: page === 1 ? 'Scaling Rust Web Apps' : 'Second page proposal',
              status: 'pending',
              applicant: { id: 'u-2', name: 'Trần Văn Nam', email: 'nam@example.com' },
              has_file: false,
              submitted_at: '2027-01-02T00:00:00Z',
              updated_at: '2027-01-02T00:00:00Z',
            },
          ],
          meta: { page, page_size: 10, total_items: 30, total_pages: 3 },
        });
      }
      if (url.includes('/notification-summary')) {
        summaryCalls += 1;
        return jsonResponse({
          event_id: ev.id,
          outbox_status: 'processed',
          outbox_attempts: 1,
          fanout_cursor: null,
          fanout_upper_bound: null,
          recipients_created: 12,
          total: 12,
          pending: 0,
          sending: 0,
          sent: 11,
          failed: 1,
          skipped: 0,
        });
      }
      return jsonResponse({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
      });
    });

    const { container } = render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminLayout><AdminEventDetailPage /></AdminLayout>} />
          <Route path="/admin/events" element={<PathEcho />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('heading', { name: 'Workshop Kiến Trúc Loco' })).toBeInTheDocument();
    const confirmedCount = screen.getByText('15/80');
    expect(confirmedCount.closest('dl')).toHaveTextContent('Speaker applicationsClosed');
    expect(screen.getByRole('heading', { name: 'Workshop Kiến Trúc Loco' })).toHaveClass('sm:text-2xl');
    expect(confirmedCount.closest('dl')).toHaveTextContent('Approved');
    const eventPage = within(container.querySelector<HTMLElement>('[data-slot="admin-page"]')!);
    const duplicate = eventPage.getByRole('button', { name: 'Duplicate event' });
    const audit = eventPage.getByRole('link', { name: 'View audit log' });
    for (const [name, sibling, href] of [
      ['Check-in', duplicate, '/admin/check-in?event_id=ev-admin-1'],
      ['Edit', duplicate, '/admin/events/ev-admin-1/edit'],
      ['View public page', audit, '/events/ev-admin-1'],
    ] as const) {
      const action = eventPage.getByRole('link', { name });
      expect(action).toHaveAttribute('href', href);
      expect(action).toHaveAttribute('data-slot', 'button');
      expect(action.className).toBe(sibling.className);
    }
    expect(await screen.findByText('Phạm Bảo Anh')).toBeInTheDocument();
    expect(screen.queryByRole('navigation', { name: /event navigation|event pages/i })).not.toBeInTheDocument();
    expect(screen.getAllByText(ev.title)).toHaveLength(1);
    expect(screen.queryByRole('navigation', { name: 'Pagination' })).not.toBeInTheDocument();
    expect(container.querySelector('[style]')).toBeNull();
    const tabs = screen.getByRole('tablist');
    expect(tabs).toHaveAttribute('data-slot', 'event-section-nav');
    for (const category of ['People', 'Before the event', 'During the event', 'After the event']) {
      expect(within(tabs).getByText(category)).toBeInTheDocument();
    }
    expect(eventPage.getByRole('group', { name: 'Event editing and publishing' })).toBeInTheDocument();
    expect(eventPage.getByRole('group', { name: 'On-site operations' })).toBeInTheDocument();
    expect(eventPage.queryByRole('region', { name: 'Event management' })).toBeNull();
    expect(within(tabs).getAllByRole('tab', { selected: true })).toEqual([
      within(tabs).getByRole('tab', { name: /Attendees/ }),
    ]);
    const panel = screen.getByRole('tabpanel', { name: /Attendees/ });
    expect(tabs.compareDocumentPosition(panel) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByRole('tab', { name: /Speaker proposals/ })).toHaveAttribute('tabindex', '-1');
    fireEvent.keyDown(screen.getByRole('tab', { name: /Attendees/ }), { key: 'ArrowRight' });
    expect(screen.getByRole('tab', { name: /Speaker proposals/ })).toHaveFocus();
    expect(screen.getByRole('tabpanel', { name: /Speaker proposals/ })).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole('tab', { name: /Speaker proposals/ }), { key: 'ArrowLeft' });
    expect(screen.getByRole('tab', { name: /Attendees/ })).toHaveFocus();
    fireEvent.click(screen.getByRole('tab', { name: 'Agenda' }));
    expect(screen.getByRole('tabpanel', { name: 'Agenda' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: /Recap/ }));
    expect(screen.queryByRole('button', { name: /Save recap/ })).not.toBeInTheDocument();

    // Switch to submissions tab
    fireEvent.click(screen.getByRole('tab', { name: /Speaker proposals/i }));
    expect(await screen.findByText('Scaling Rust Web Apps')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Trần Văn Nam' })).toHaveAttribute('href', '/admin/users/u-2');
    const proposalDetails = screen.getByRole('link', { name: 'View details' });
    expect(proposalDetails).toHaveAttribute('href', '/admin/submissions/sub-ev-1');
    expect(screen.getByRole('link', { name: 'Open speaker review queue' })).toHaveAttribute(
      'href', '/admin/review?event_id=ev-admin-1',
    );
    const proposalTop = await expectPairedPagination(proposalDetails, () => screen.findByText('Second page proposal'));
    expect(proposalTop).toHaveTextContent('Page 2 of 3');
    expect(screen.getAllByRole('navigation', { name: 'Pagination' })[1]).toHaveTextContent('Page 2 of 3');
    fireEvent.click(within(proposalTop).getByRole('button', { name: 'Previous' }));
    expect(await screen.findByText('Scaling Rust Web Apps')).toBeInTheDocument();

    // Switch to notifications tab (draft summary fallback)
    fireEvent.click(screen.getByRole('tab', { name: /Email log/i }));
    expect(
      await screen.findByText(/No email delivery stats yet \(event is a draft\)/i),
    ).toBeInTheDocument();

    expect(screen.getByRole('link', { name: 'View email log details' })).toHaveAttribute(
      'href', '/admin/notifications?event_id=ev-admin-1&notification_type=event_published',
    );

    // Test remove event modal on draft first
    expect(screen.getByText('Danger zone').closest('details')).not.toHaveAttribute('open');
    fireEvent.click(screen.getByText('Danger zone'));
    fireEvent.click(screen.getByRole('button', { name: /Remove event/i }));
    const deleteDialog = await screen.findByRole('dialog');
    fireEvent.click(within(deleteDialog).getByRole('button', { name: 'Remove permanently' }));
    await waitFor(() => {
      expect(deleteCalls).toBe(1);
    });
    expect(await screen.findByTestId('path-echo')).toHaveTextContent('/admin/events');

    // Re-render fresh draft instance to verify publish modal
    cleanup();
    render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );
    fireEvent.click(await screen.findByRole('button', { name: /Publish/i }));
    const publishDialog = await screen.findByRole('dialog');
    const detailCallsBeforePublish = detailCalls;
    fireEvent.click(within(publishDialog).getByRole('button', { name: 'Confirm publish' }));
    await waitFor(() => {
      expect(publishCalls).toBe(1);
      expect(summaryCalls).toBe(1);
      expect(detailCalls).toBe(detailCallsBeforePublish);
    });
    expect(
      await screen.findByText(/Event published and notification emails queued/i),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: 'Email log' }));
    expect(await screen.findByText('Recipient list ready')).toBeInTheDocument();
    expect(screen.queryByText('Outbox status')).toBeNull();
  });

  it.each([
    ['draft', 'Agenda'],
    ['published', 'Email log'],
    ['completed', 'Feedback'],
  ] as const)('prioritizes the stage for %s while retaining deep-linked tabs', async (status, firstTab) => {
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue({ role: 'admin' } as UserView);
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const pathname = new URL(String(input), 'http://localhost').pathname;
      return pathname === '/api/v1/admin/events/ev-admin-1'
        ? jsonResponse(makeEvent(status))
        : jsonResponse({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
    });
    render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1?tab=announcements']}>
        <Routes><Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} /></Routes>
      </MemoryRouter>,
    );
    const tabs = within(await screen.findByRole('tablist', { name: 'Event management sections' }));
    expect(tabs.getAllByRole('tab')[0]).toHaveAccessibleName(firstTab);
    expect(tabs.getByRole('tab', { name: 'Email log', selected: true })).toHaveAttribute('aria-controls', screen.getByRole('tabpanel', { name: 'Email log' }).id);
    expect(tabs.getByRole('tab', { name: 'Event staff' })).toBeInTheDocument();
  });

  it.each([
    { approved: 5, pending: 3, capacity: 80, summaryPending: 4, expected: ['5', '3', '80'] },
    { approved: 0, pending: 3, capacity: 0, summaryPending: 0, expected: ['0', '3', 'Unlimited'] },
    { approved: null, pending: undefined, capacity: 80, summaryPending: undefined, expected: ['Unavailable', 'Unavailable', '80'] },
  ])('shows real selection counts before opening the finalize preview ($expected)', async ({
    approved, pending, capacity, summaryPending, expected,
  }) => {
    vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue({ role: 'admin' } as UserView);
    const event = {
      ...makeEvent('published'),
      registered_count: approved,
      pending_application_count: pending,
      capacity,
    };
    let finishAttendees!: (response: Response) => void;
    const attendeeResponse = new Promise<Response>((resolve) => { finishAttendees = resolve; });
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const pathname = new URL(String(input), 'http://localhost').pathname;
      if (pathname === `/api/v1/admin/events/${event.id}`) return jsonResponse(event);
      if (pathname === `/api/v1/admin/events/${event.id}/registrations`) return attendeeResponse;
      return jsonResponse({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
    });
    render(
      <MemoryRouter initialEntries={[`/admin/events/${event.id}`]}>
        <Routes><Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} /></Routes>
      </MemoryRouter>,
    );

    fireEvent.click(await screen.findByText('Curated registration'));
    const selection = within(screen.getByRole('region', { name: 'Finalize attendee selection' }));
    const [expectedApproved, expectedPending, expectedCapacity] = expected;
    expect(selection.getByText('Approved').nextElementSibling).toHaveTextContent(expectedApproved);
    expect(selection.getByText('Pending').nextElementSibling).toHaveTextContent(expectedPending);
    expect(selection.getByText('Capacity').nextElementSibling).toHaveTextContent(expectedCapacity);

    await act(async () => {
      finishAttendees(Response.json({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
        summary: summaryPending === undefined ? undefined : { pending: summaryPending },
      }));
    });
    expect(selection.getByText('Pending').nextElementSibling).toHaveTextContent(String(summaryPending ?? expectedPending));
    expect(selection.getByRole('button', { name: 'Finalize selection' })).toBeEnabled();
    expect(fetchMock.mock.calls.some(([url]) => String(url).includes('/finalize'))).toBe(false);
  });

  it.each([390, 1024, 1280])('keeps the ended roster reachable at %i px with role-safe names and paired pagers', async (width) => {
    vi.stubGlobal('matchMedia', vi.fn(() => ({
      matches: width < 1024,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })));
    const event = { ...makeEvent('completed'), recap_markdown: 'Published notes' };
    const reason = 'Long reason for attending. '.repeat(12).trim();
    const admin = { role: 'admin' } as UserView;
    const auth = vi.spyOn(adminAuth, 'useSafeAuthUser').mockReturnValue(admin);
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = String(input);
      if (url.endsWith(`/admin/events/${event.id}`)) return jsonResponse(event);
      if (url.includes('/registrations?')) {
        const page = Number(new URL(url, 'https://example.test').searchParams.get('page'));
        return jsonResponse({
          data: [{
            id: 'att-1',
            status: 'registered',
            has_checked_in: true,
            checked_in_at: '2027-08-15T02:00:00Z',
            check_in_method: 'qr',
            effective_status: 'event_completed',
            applied_at: '2027-08-14T18:25:00Z',
            attendee: {
              id: 'u-1',
              name: page === 1 ? 'Long Attendee Name' : 'Second Page Attendee',
              email: 'workshop.attendee@example.com',
            },
            application: { reason, answers: [{ question_label: 'Experience', answer: 'Several years' }] },
          }, {
            id: 'att-2',
            status: 'pending',
            effective_status: 'event_completed',
            attendee: { id: 'u-2', name: 'Unreviewed Attendee', email: 'pending@example.com' },
          }],
          summary: { registered: 15, checked_in: 1, stale_pending_count: 2 },
          meta: { page, page_size: 10, total_items: 300, total_pages: 30 },
        });
      }
      if (url.endsWith('/agenda')) {
        return jsonResponse({ data: [{
          id: 'agenda-1',
          title: 'Closing panel',
          starts_at: event.starts_at,
          ends_at: event.ends_at,
          speaker_name: 'Invited guest',
          description: 'Audience recap',
          room: 'Main hall',
          display_order: 1,
        }] });
      }
      if (url.endsWith('/intake-questions')) {
        const question = {
          id: 'q-1', label: 'Which track?', help_text: 'Choose one track.',
          field_type: 'single_select', options: ['Cloud', 'Web'], is_required: true,
          answer_count: 12, can_change_type: false, display_order: 1,
          created_at: event.created_at, updated_at: event.updated_at,
        };
        return jsonResponse({
          max_active_questions: 8,
          active: [{ ...question, status: 'active' }],
          archived: [{ ...question, id: 'q-2', label: 'Previous question', status: 'archived' }],
        });
      }
      if (url.includes('/people-lookup?')) {
        return jsonResponse({ data: [{
          user_id: 'u-4', name: 'Restricted Member', email: 'restricted@example.com',
          event_status: 'revoked', has_active_restriction: true,
        }] });
      }
      if (url.endsWith('/staff/st-1/revoke')) return jsonResponse({ status: 'revoked' });
      if (url.includes('/staff?')) {
        const page = Number(new URL(url, 'https://example.test').searchParams.get('page'));
        return jsonResponse({
          data: [{
            id: 'st-1',
            staff_role: 'check_in_staff',
            status: 'active',
            user: { id: 'u-2', name: page === 1 ? 'Gate Staff' : 'Second Page Staff', email: 'gate@example.com' },
            granted_by: { id: 'u-admin', name: 'Global Admin' },
            created_at: event.created_at,
          }],
          meta: { page, page_size: 10, total_items: 20, total_pages: 2 },
          summary: { active_check_in_staff: 1, active_co_organizers: 0, revoked: 0 },
        });
      }
      if (url.includes('/questions?')) {
        return jsonResponse({ data: [{
          id: 'qa-1',
          body: 'How do I get the slides?',
          author: { id: 'u-3', name: 'Question Author' },
          status: 'open',
          upvote_count: 2,
          created_at: event.created_at,
        }] });
      }
      if (url.endsWith('/venue-map')) return jsonResponse({}, 404);
      return jsonResponse({ data: [], meta: { page: 1, page_size: 10, total_items: 0, total_pages: 1 } });
    });
    const route = (
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>
    );
    const { rerender } = render(route);

    const attendee = await screen.findByRole('link', { name: 'Long Attendee Name' });
    expect(attendee).toHaveAttribute('href', '/admin/users/u-1');
    expect(attendee.closest(width < 1024 ? 'article' : 'tr')).not.toBeNull();
    const firstRow = within(attendee.closest(width < 1024 ? 'article' : 'tr')!);
    if (width < 1024) {
      expect(firstRow.getByText('More details')).toBeInTheDocument();
    } else {
      expect(firstRow.getByText(reason)).toHaveAttribute('title', reason);
      expect(firstRow.getByText(reason)).toHaveClass('truncate');
      const checkIn = firstRow.getByText(/· QR/);
      expect(checkIn).toHaveClass('truncate');
      expect(checkIn).toHaveAttribute('title', expect.stringMatching(/Checked in \(/));
      const email = firstRow.getByText('workshop.attendee@example.com');
      expect(email).toHaveClass('block', 'truncate');
      expect(email).toHaveAttribute('title', 'workshop.attendee@example.com');
      expect(email.previousElementSibling).toBe(attendee);
      const appliedDate = firstRow.getByText('Aug 15');
      expect(appliedDate.tagName).toBe('TIME');
      expect(appliedDate).toHaveClass('whitespace-nowrap');
      expect(appliedDate).toHaveAttribute('title', '08/15/2027, 01:25 AM');
      expect(appliedDate).toHaveAttribute('datetime', '2027-08-14T18:25:00Z');
    }
    expect(firstRow.getByRole('link', { name: 'Details' })).toHaveAttribute('href', '/admin/registrations/att-1');
    const attendeeTop = await expectPairedPagination(attendee, () => screen.findByRole('link', { name: 'Second Page Attendee' }));
    expect(attendeeTop).toHaveTextContent('Page 2 of 30');
    expect(screen.getAllByRole('navigation', { name: 'Pagination' })[1]).toHaveTextContent('Page 2 of 30');
    fireEvent.click(within(attendeeTop).getByRole('button', { name: 'Previous' }));
    await screen.findByRole('link', { name: 'Long Attendee Name' });
    expect(fetchMock.mock.calls.some(([input]) => String(input).includes('page_size=10'))).toBe(true);
    expect(screen.queryByText('Curated registration')).toBeNull();
    const restrictions = screen.getByText('Participation restrictions');
    expect(restrictions.parentElement).not.toHaveAttribute('open');
    fireEvent.click(restrictions);
    fireEvent.change(screen.getByRole('textbox', { name: 'Find a person with a participation restriction' }), { target: { value: 'Restricted' } });
    fireEvent.click(screen.getByRole('button', { name: 'Search people' }));
    expect(await screen.findByRole('link', { name: 'Restricted Member' })).toHaveAttribute('href', '/admin/users/u-4');
    expect(screen.getByRole('button', { name: 'Lift restriction' })).toBeEnabled();
    expect(screen.queryByRole('button', { name: 'Add as attendee' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Finalize selection' })).toBeNull();
    expect(screen.queryByRole('checkbox', { name: /Select application/i })).toBeNull();
    expect(firstRow.getByText('Approved')).toBeInTheDocument();
    expect(screen.getByText('Not reviewed')).toBeInTheDocument();
    expect(screen.queryByText('Event completed', { exact: true })).toBeNull();
    fireEvent.change(screen.getByLabelText('Status'), { target: { value: 'pending' } });
    expect(screen.queryByText('Pending approval backlog')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Pending > 48h' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Open registration review queue' })).toBeNull();
    const filters = screen.getByRole('region', { name: 'Filters' });
    const exports = screen.getByRole('region', { name: 'Export roster' });
    const exportButton = within(exports).getByRole('button', { name: 'Export confirmed roster CSV' });
    const csvScope = within(exports).getByRole('combobox', { name: 'CSV export scope' });
    const exportGroup = exportButton.parentElement!;
    expect(exports).toContainElement(exportGroup);
    expect(filters).not.toContainElement(csvScope);
    expect(exportButton).toHaveAccessibleDescription(/table filters, RSVP reconfirmation, and pagination do not affect/i);
    expect(exportGroup).toHaveClass('ui-flex-wrap', 'ui-items-end');
    expect(exportGroup).not.toHaveClass('items-end');
    expect(csvScope.parentElement?.parentElement).toBe(exportGroup);
    expect(exportButton).toBeEnabled();

    fireEvent.click(screen.getByRole('tab', { name: 'Agenda' }));
    const agenda = await screen.findByRole('list', { name: 'Agenda items' });
    expect(agenda).toHaveClass('overflow-y-auto', 'divide-y');
    expect(agenda.querySelector('[data-slot="card"]')).toBeNull();
    fireEvent.click(within(agenda).getByRole('button', { name: /Closing panel/ }));
    expect(within(agenda).getByText('Invited guest')).toBeInTheDocument();
    expect(within(agenda).getByText(/2027-08-15.*Asia\/Ho_Chi_Minh/)).toBeInTheDocument();
    expect(within(agenda).queryByRole('textbox', { name: 'Title' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Add item' })).toBeNull();
    expect(screen.queryByRole('button', { name: /Remove item/ })).toBeNull();
    expect(screen.queryByText('Participation restrictions')).toBeNull();

    fireEvent.click(screen.getByRole('tab', { name: 'Event staff' }));
    const staffLink = await screen.findByRole('link', { name: 'Gate Staff' });
    expect(staffLink).toHaveAttribute('href', '/admin/users/u-2');
    const staffTop = await expectPairedPagination(staffLink, () => screen.findByRole('link', { name: 'Second Page Staff' }));
    expect(staffTop).toHaveTextContent('Page 2 of 2');
    expect(screen.getAllByRole('navigation', { name: 'Pagination' })[1]).toHaveTextContent('Page 2 of 2');
    fireEvent.click(within(staffTop).getByRole('button', { name: 'Previous' }));
    await screen.findByRole('link', { name: 'Gate Staff' });
    expect(screen.queryByRole('button', { name: 'Assign' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Revoke access' }));
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Confirm revoke' }));
    expect(await screen.findByText('Revoked staff access for Gate Staff.')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: 'Live Q&A & map' }));
    const questions = await screen.findByRole('region', { name: 'Q&A questions' });
    expect(questions).toHaveClass('overflow-y-auto');
    expect(within(questions).getByRole('link', { name: 'Question Author' })).toHaveAttribute('href', '/admin/users/u-3');
    expect(within(questions).getByRole('button', { name: 'Hide' })).toBeEnabled();
    expect(fetchMock.mock.calls.some(([input]) => String(input).includes('/live-analytics'))).toBe(false);

    fireEvent.click(screen.getByRole('tab', { name: 'Intake questions' }));
    const intake = await screen.findByRole('region', { name: 'Active intake questions' });
    expect(intake).toHaveTextContent('Which track?');
    expect(within(intake).queryByRole('textbox', { name: /label/i })).toBeNull();
    expect(screen.getByRole('list', { name: 'Archived intake questions' })).toHaveTextContent('Previous question');

    auth.mockReturnValue({ role: 'user' } as UserView);
    rerender(<>{route}</>);
    fireEvent.click(screen.getByRole('tab', { name: /Attendees/ }));
    expect(await screen.findByText('Long Attendee Name')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Long Attendee Name' })).toBeNull();
  });

  it('validates cancel reason and executes cancel-event modal on published event', async () => {
    let ev = makeEvent('published');
    let detailCalls = 0;
    let summaryCalls = 0;
    const cancelBodies: Record<string, unknown>[] = [];
    const registrationQueries: string[] = [];

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.includes('/registrations?')) registrationQueries.push(url);
      if (url.endsWith(`/api/v1/events/${ev.id}`)) return jsonResponse(ev);
      if (url.endsWith(`/api/v1/admin/events/${ev.id}`) && (!init?.method || init.method === 'GET')) {
        detailCalls += 1;
        return jsonResponse(ev);
      }
      if (url.endsWith(`/api/v1/admin/events/${ev.id}/cancel`) && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as Record<string, unknown>;
        cancelBodies.push(body);
        ev = makeEvent('cancelled');
        return jsonResponse(ev);
      }
      if (url.includes('/capacity')) {
        return jsonResponse({ error: 'not_found' }, 404);
      }
      if (url.includes('/notification-summary')) {
        summaryCalls += 1;
        return jsonResponse({
          event_id: ev.id,
          outbox_status: 'processed',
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
        });
      }
      return jsonResponse({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
      });
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    await waitFor(() => expect(summaryCalls).toBe(1));
    expect(screen.getByRole('link', { name: 'Review applications' })).toHaveAttribute(
      'href', `/admin/registrations?event_id=${ev.id}&status=pending`,
    );
    fireEvent.change(screen.getByLabelText('Status'), { target: { value: 'pending' } });
    fireEvent.click(screen.getByRole('button', { name: 'Pending > 48h' }));
    await waitFor(() => expect(registrationQueries.at(-1)).toContain('stale_hours=48'));
    const detailCallsBeforeCancel = detailCalls;
    fireEvent.click(screen.getByRole('button', { name: /Cancel event/i }));
    const dialog = await screen.findByRole('dialog');

    fireEvent.change(within(dialog).getByLabelText(/Cancellation reason/i), {
      target: { value: 'Địa điểm bảo trì khẩn cấp' },
    });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm cancellation' }));

    await waitFor(() => {
      expect(summaryCalls).toBe(2);
      expect(detailCalls).toBe(detailCallsBeforeCancel);
      expect(cancelBodies).toEqual([{ reason: 'Địa điểm bảo trì khẩn cấp' }]);
    });
    expect(await screen.findByText('Event canceled.')).toBeInTheDocument();
    await waitFor(() => {
      expect(registrationQueries.at(-1)).toContain('status=pending');
      expect(registrationQueries.at(-1)).not.toContain('stale_hours');
    });
  });

  it('ignores a late publish response after switching events', async () => {
    const first = makeEvent();
    const second = { ...first, id: 'ev-admin-2', title: 'Second workshop' };
    let finishPublish!: (response: Response) => void;
    let finishSecond!: (response: Response) => void;
    const publishResponse = new Promise<Response>((resolve) => { finishPublish = resolve; });
    const secondResponse = new Promise<Response>((resolve) => { finishSecond = resolve; });
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      const url = String(input);
      if (url.endsWith('/ev-admin-1/publish')) return publishResponse;
      if (url.endsWith('/ev-admin-1')) return jsonResponse(first);
      if (url.endsWith('/ev-admin-2')) return secondResponse;
      if (url.includes('/notification-summary') || url.includes('/capacity')) {
        return jsonResponse({ error: 'not_found' }, 404);
      }
      return jsonResponse({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
      });
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Link to="/admin/events/ev-admin-2">Open second event</Link>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminEventDetailPage />} />
        </Routes>
      </MemoryRouter>,
    );

    fireEvent.click(await screen.findByRole('button', { name: /Publish/i }));
    fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Confirm publish' }));
    await waitFor(() => expect(fetchMock.mock.calls.some(([url]) => String(url).endsWith('/ev-admin-1/publish'))).toBe(true));

    fireEvent.click(screen.getByRole('link', { name: 'Open second event' }));
    await act(async () => finishSecond(await jsonResponse(second)));
    expect(await screen.findByRole('heading', { name: second.title })).toBeInTheDocument();

    await act(async () => finishPublish(await jsonResponse(makeEvent('published'))));
    expect(screen.getByRole('heading', { name: second.title })).toBeInTheDocument();
    expect(screen.queryByText(/Event published and notification emails queued/)).not.toBeInTheDocument();
    expect(fetchMock.mock.calls.some(([url]) => String(url).endsWith('/ev-admin-1/notification-summary'))).toBe(false);
  });

  it('allows removing a published event after confirmation and redirects to /admin/events', async () => {
    const ev = makeEvent('published');
    let deleteCalls = 0;

    vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url.endsWith(`/api/v1/events/${ev.id}`)) return jsonResponse(ev);
      if (url.endsWith(`/api/v1/admin/events/${ev.id}`) && (!init?.method || init.method === 'GET')) {
        return jsonResponse(ev);
      }
      if (url.endsWith(`/api/v1/admin/events/${ev.id}`) && init?.method === 'DELETE') {
        deleteCalls += 1;
        return Promise.resolve(new Response(null, { status: 204 }));
      }
      if (url.includes('/capacity')) {
        return jsonResponse({ error: 'not_found' }, 404);
      }
      if (url.includes('/notification-summary')) {
        return jsonResponse({
          event_id: ev.id,
          outbox_status: 'processed',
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
        });
      }
      return jsonResponse({
        data: [],
        meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 },
      });
    });

    render(
      <MemoryRouter initialEntries={['/admin/events/ev-admin-1']}>
        <Routes>
          <Route path="/admin/events/:eventId" element={<AdminLayout><AdminEventDetailPage /></AdminLayout>} />
          <Route path="/admin/events" element={<PathEcho />} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByRole('button', { name: /Cancel event/i })).toBeInTheDocument();
    expect(screen.getByText('Danger zone').closest('details')).not.toHaveAttribute('open');
    fireEvent.click(screen.getByText('Danger zone'));
    fireEvent.click(screen.getByRole('button', { name: /Remove event/i }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('button', { name: 'Keep event' })).toHaveFocus();
    expect(within(dialog).getByText(/15 confirmed attendees/i)).toBeInTheDocument();
    expect(
      within(dialog).getByText(/does not send cancellation emails to attendees/i),
    ).toBeInTheDocument();

    fireEvent.click(within(dialog).getByRole('button', { name: 'Remove permanently' }));
    await waitFor(() => {
      expect(deleteCalls).toBe(1);
    });
    expect(await screen.findByTestId('path-echo')).toHaveTextContent('/admin/events');
  });
});
