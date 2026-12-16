import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, useLocation, useNavigate, useNavigationType } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AdminNotificationsPage } from '../../pages/admin/AdminNotificationsPage';

function notificationRow(index: number, read = false) {
  return {
    id: `notice-${index}`,
    title: `Event update ${index}`,
    body: 'Registration update',
    read,
    created_at: '2026-11-10T09:00:00Z',
  };
}

function listNotifications(rows: ReturnType<typeof notificationRow>[], unreadOnly: boolean, page: number) {
  const unread = rows.filter((row) => !row.read);
  const filtered = unreadOnly ? unread : rows;
  return Response.json({
    data: filtered.slice((page - 1) * 20, page * 20),
    unread_count: unread.length,
    meta: { page, page_size: 20, total_pages: Math.ceil(filtered.length / 20), total_items: filtered.length },
  });
}

function mockMember() {
  return Response.json({ id: 'u-1', name: 'Member', role: 'user', status: 'active', email_verified: true });
}

function NotificationHistory() {
  const navigate = useNavigate();
  const { search } = useLocation();
  const navigationType = useNavigationType();
  return <>
    <output aria-label="Query">{search}</output>
    <output aria-label="Navigation type">{navigationType}</output>
    <button onClick={() => navigate(-1)}>Back</button>
  </>;
}

function renderNotifications(search: string) {
  render(<MemoryRouter initialEntries={[`/me/notifications${search}`]}>
    <AuthProvider><AppRoutes /><NotificationHistory /></AuthProvider>
  </MemoryRouter>);
}

describe('Finding 24 (Suppressions) & Finding 25 (In-app Notifications UI)', () => {
  beforeEach(() => {
    clearCsrfToken();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    clearCsrfToken();
    cleanup();
  });

  it('shows unread notification count in bell, marks individual and all read on /me/notifications', async () => {
    setCsrfToken('csrf-user');
    let notifications = [
      {
        id: 'notif-1',
        notification_type: 'registration_approved',
        title: 'Registration approved',
        body: 'Your spot for Cloud Summit is confirmed.',
        target_path: '/me/events/ev-1',
        event_id: 'ev-1',
        read: false,
        read_at: null,
        created_at: '2026-11-10T10:00:00Z',
      },
      {
        id: 'notif-2',
        notification_type: 'announcement',
        title: 'Room updated',
        body: 'Moved to Hall B.',
        target_path: '/events/ev-1?tab=announcements',
        event_id: 'ev-1',
        read: true,
        read_at: '2026-11-10T11:00:00Z',
        created_at: '2026-11-10T09:00:00Z',
      },
    ];

    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = typeof input === 'string' ? input : input.toString();
      if (url === '/api/v1/me') {
        return new Response(
          JSON.stringify({
            id: 'u-1',
            email: 'member@example.com',
            name: 'Member User',
            role: 'user',
            status: 'active',
            email_verified: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/me/notifications?')) {
        const unreadOnly = url.includes('unread_only=true');
        const page = Number(new URL(url, 'https://example.test').searchParams.get('page') ?? '1');
        const rows = unreadOnly ? notifications.filter((n) => !n.read) : notifications;
        return new Response(
          JSON.stringify({
            data: rows,
            meta: { page, page_size: 20, total_pages: 2, total_items: 21 },
            unread_count: notifications.filter((n) => !n.read).length,
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/me/notifications/notif-1/read' && init?.method === 'POST') {
        notifications = notifications.map((n) =>
          n.id === 'notif-1' ? { ...n, read: true, read_at: '2026-11-10T12:00:00Z' } : n,
        );
        return new Response(
          JSON.stringify({
            notification: notifications[0],
            unread_count: 0,
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/me/notifications']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    const notification = await screen.findByRole('heading', { name: 'Registration approved' });
    const [top, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(top.compareDocumentPosition(notification) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bottom.compareDocumentPosition(notification) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    expect(await screen.findByLabelText(/Notifications \(1 unread\)/i)).toBeInTheDocument();

    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    await waitFor(() => expect(top.parentElement).toHaveFocus());
    expect(top).toHaveTextContent('Page 2 of 2');

    fireEvent.click(screen.getByRole('button', { name: /Mark read/i }));
    await waitFor(() =>
      expect(screen.getByLabelText(/^Notifications$/i)).toBeInTheDocument(),
    );
  });

  it('distinguishes zero notifications from a filtered zero and restores the tab on Back', async () => {
    setCsrfToken('csrf-user');
    const rows = Array.from({ length: 21 }, (_, index) => notificationRow(index + 1, true));
    let hasHistory = true;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname === '/api/v1/me') {
        return Response.json({ id: 'u-1', name: 'Member', role: 'user', status: 'active', email_verified: true });
      }
      if (url.pathname === '/api/v1/me/notifications') {
        const unreadOnly = url.searchParams.get('unread_only') === 'true';
        const page = Number(url.searchParams.get('page') ?? '1');
        return listNotifications(hasHistory ? rows : [], unreadOnly, page);
      }
      return new Response('{}', { status: 404 });
    });
    renderNotifications('?fixture=1&page=2');

    expect(await screen.findByRole('heading', { name: 'Event update 21' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: 'Unread (0)' }));
    expect(await screen.findByText('No unread notifications', { exact: true })).toBeInTheDocument();
    expect(screen.getByLabelText('Query')).toHaveTextContent('?fixture=1&tab=unread');
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(await screen.findByRole('heading', { name: 'Event update 21' })).toBeInTheDocument();
    expect(screen.getByLabelText('Query')).toHaveTextContent('?fixture=1&page=2');
    fireEvent.click(screen.getByRole('tab', { name: 'Unread (0)' }));
    expect(await screen.findByText('No unread notifications', { exact: true })).toBeInTheDocument();
    hasHistory = false;
    fireEvent.click(screen.getByRole('button', { name: 'Show all notifications' }));
    expect(await screen.findByText('No notifications yet', { exact: true })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Browse events' })).toHaveAttribute('href', '/events');
  });

  it('refreshes the selected tab after Mark all read and ignores a stale response after Back', async () => {
    setCsrfToken('csrf-user');
    let rows = [notificationRow(1)];
    let finishMutation!: (response: Response) => void;
    let finishAllRefresh!: (response: Response) => void;
    const mutation = new Promise<Response>((resolve) => { finishMutation = resolve; });
    const allRefresh = new Promise<Response>((resolve) => { finishAllRefresh = resolve; });
    let mutationStarted = false;
    let allRefreshSignal: AbortSignal | null | undefined;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname === '/api/v1/me') return mockMember();
      if (url.pathname === '/api/v1/me/notifications/read-all' && init?.method === 'POST') {
        mutationStarted = true;
        return mutation;
      }
      if (url.pathname === '/api/v1/me/notifications') {
        const unreadOnly = url.searchParams.get('unread_only') === 'true';
        if (!unreadOnly && rows[0].read) {
          allRefreshSignal = init?.signal;
          return allRefresh;
        }
        return listNotifications(rows, unreadOnly, 1);
      }
      return new Response('{}', { status: 404 });
    });
    renderNotifications('?fixture=1&tab=unread');

    expect(await screen.findByRole('heading', { name: 'Event update 1' })).toBeVisible();
    fireEvent.click(screen.getByRole('button', { name: 'Mark all read' }));
    await waitFor(() => expect(mutationStarted).toBe(true));
    fireEvent.click(screen.getByRole('tab', { name: 'All' }));
    expect(await screen.findByRole('heading', { name: 'Event update 1' })).toBeVisible();
    await act(async () => {
      rows = [notificationRow(1, true)];
      finishMutation(Response.json({ unread_count: 0 }));
    });
    await waitFor(() => expect(allRefreshSignal).toBeDefined());
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(await screen.findByText('No unread notifications', { exact: true })).toBeVisible();
    expect(allRefreshSignal?.aborted).toBe(true);
    await act(async () => {
      finishAllRefresh(listNotifications([notificationRow(99)], false, 1));
    });

    expect(screen.getByRole('tab', { name: 'Unread (0)', selected: true })).toBeVisible();
    expect(screen.getByLabelText('Query')).toHaveTextContent('?fixture=1&tab=unread');
    expect(screen.getByText('No unread notifications', { exact: true })).toBeVisible();
    expect(screen.queryByRole('heading', { name: 'Event update 99' })).toBeNull();
  });

  it('cancels Try again when Back selects another page in the same tab', async () => {
    const rows = Array.from({ length: 21 }, (_, index) => notificationRow(index + 1));
    let pageTwoCalls = 0;
    let retrySignal: AbortSignal | null | undefined;
    let finishRetry!: (response: Response) => void;
    const retry = new Promise<Response>((resolve) => { finishRetry = resolve; });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname === '/api/v1/me') return mockMember();
      if (url.pathname === '/api/v1/me/notifications') {
        const page = Number(url.searchParams.get('page') ?? '1');
        if (page === 2) {
          pageTwoCalls += 1;
          if (pageTwoCalls === 1) return Response.json({}, { status: 500 });
          retrySignal = init?.signal;
          return retry;
        }
        return listNotifications(rows, true, page);
      }
      return new Response('{}', { status: 404 });
    });
    renderNotifications('?fixture=1&tab=unread');

    expect(await screen.findByRole('heading', { name: 'Event update 1' })).toBeVisible();
    const [top] = screen.getAllByRole('navigation', { name: 'Pagination' });
    fireEvent.click(within(top).getByRole('button', { name: 'Next' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(retrySignal).toBeDefined());
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(await screen.findByRole('heading', { name: 'Event update 1' })).toBeVisible();
    expect(retrySignal?.aborted).toBe(true);
    await act(async () => {
      finishRetry(listNotifications(rows, true, 2));
    });

    expect(screen.getByLabelText('Query')).toHaveTextContent('?fixture=1&tab=unread');
    expect(screen.getByRole('heading', { name: 'Event update 1' })).toBeVisible();
    expect(screen.queryByRole('heading', { name: 'Event update 21' })).toBeNull();
    expect(screen.getByRole('tab', { name: 'Unread (21)', selected: true })).toBeVisible();
  });

  it('replaces an out-of-range unread page after marking its last item read', async () => {
    setCsrfToken('csrf-user');
    let rows = Array.from({ length: 21 }, (_, index) => notificationRow(index + 1));
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname === '/api/v1/me') return mockMember();
      if (url.pathname === '/api/v1/me/notifications') {
        const unreadOnly = url.searchParams.get('unread_only') === 'true';
        const page = Number(url.searchParams.get('page') ?? '1');
        return listNotifications(rows, unreadOnly, page);
      }
      if (url.pathname === '/api/v1/me/notifications/notice-21/read' && init?.method === 'POST') {
        const notification = notificationRow(21, true);
        rows = [...rows.slice(0, -1), notification];
        return Response.json({ notification, unread_count: 20 });
      }
      return new Response('{}', { status: 404 });
    });
    renderNotifications('?fixture=1');

    expect(await screen.findByRole('heading', { name: 'Event update 1' })).toBeVisible();
    fireEvent.click(screen.getByRole('tab', { name: 'Unread (21)' }));
    expect(await screen.findByRole('heading', { name: 'Event update 1' })).toBeVisible();
    const [top] = screen.getAllByRole('navigation', { name: 'Pagination' });
    fireEvent.click(within(top).getByRole('button', { name: 'Next' }));
    expect(await screen.findByRole('heading', { name: 'Event update 21' })).toBeVisible();
    expect(screen.getByLabelText('Query')).toHaveTextContent('?fixture=1&tab=unread&page=2');
    fireEvent.click(screen.getByRole('button', { name: 'Mark read' }));

    expect(await screen.findByRole('heading', { name: 'Event update 1' })).toBeVisible();
    expect(screen.getByRole('tab', { name: 'Unread (20)', selected: true })).toBeVisible();
    expect(screen.getByLabelText('Query')).toHaveTextContent('?fixture=1&tab=unread');
    expect(screen.getByLabelText('Query')).not.toHaveTextContent('page=');
    expect(screen.getByLabelText('Navigation type')).toHaveTextContent('REPLACE');
    expect(screen.getAllByRole('listitem')).toHaveLength(20);
    expect(screen.queryByRole('navigation', { name: 'Pagination' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(screen.getByLabelText('Query')).toHaveTextContent('?fixture=1&tab=unread');
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(await screen.findByRole('tab', { name: 'All', selected: true })).toBeVisible();
    expect(screen.getByLabelText('Query')).toHaveTextContent('?fixture=1');
    expect(screen.getByLabelText('Query')).not.toHaveTextContent('tab=');
  });

  it('paginates the admin email delivery log from either end', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'https://example.test');
      if (url.pathname !== '/api/v1/admin/email-notifications') return new Response('{}', { status: 404 });
      const page = Number(url.searchParams.get('page') ?? '1');
      return Response.json({
        data: [{
          id: String(page),
          recipient_email: 'p' + page + '***@example.com',
          notification_type: 'event_announcement',
          status: 'sent',
          attempts: 1,
          created_at: '2026-11-05T08:00:00Z',
        }],
        meta: { page, page_size: 20, total_pages: 2, total_items: 21 },
      });
    });
    render(
      <MemoryRouter initialEntries={['/admin/notifications']}>
        <AdminNotificationsPage />
      </MemoryRouter>,
    );

    const recipient = await screen.findByText('p1***@example.com');
    const [top, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(top.compareDocumentPosition(recipient) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bottom.compareDocumentPosition(recipient) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    expect(await screen.findByText('p2***@example.com')).toBeInTheDocument();
    expect(top.parentElement).toHaveFocus();
    fireEvent.click(within(top).getByRole('button', { name: 'Previous' }));
    expect(await screen.findByText('p1***@example.com')).toBeInTheDocument();
  });

  it('lists email suppressions in AdminNotificationsPage and lifts via confirmation modal', async () => {
    setCsrfToken('csrf-admin');
    let suppressions = [
      {
        id: 'sup-1',
        email: 'bounced@example.com',
        reason: 'hard_bounce',
        source: 'webhook',
        diagnostic_code: '550 5.1.1 User unknown',
        active: true,
        suppressed_at: '2026-11-05T08:00:00Z',
        lifted_at: null,
        lifted_by: null,
        lift_reason: null,
        created_at: '2026-11-05T08:00:00Z',
        updated_at: '2026-11-05T08:00:00Z',
      },
    ];
    const liftPayloads: Array<{ lift_reason: string }> = [];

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
            mfa_enabled: true,
            created_at: '2026-01-01T00:00:00Z',
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/email-notifications?')) {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 20, total_pages: 0, total_items: 0 },
          }),
          { status: 200 },
        );
      }
      if (url.startsWith('/api/v1/admin/email-suppressions?')) {
        const page = Number(new URL(url, 'https://example.test').searchParams.get('page') ?? '1');
        return new Response(
          JSON.stringify({
            data: suppressions,
            meta: { page, page_size: 20, total_pages: suppressions.length ? 2 : 0, total_items: suppressions.length ? 21 : 0 },
            summary: { active_total: suppressions.filter((s) => s.active).length },
          }),
          { status: 200 },
        );
      }
      if (url === '/api/v1/admin/email-suppressions/sup-1/lift' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body ?? '{}')) as { lift_reason: string };
        liftPayloads.push(body);
        suppressions = [];
        return new Response(
          JSON.stringify({
            id: 'sup-1',
            email: 'bounced@example.com',
            reason: 'hard_bounce',
            source: 'webhook',
            diagnostic_code: '550 5.1.1 User unknown',
            active: false,
            suppressed_at: '2026-11-05T08:00:00Z',
            lifted_at: '2026-11-06T09:00:00Z',
            lifted_by: { id: 'u-admin', name: 'Admin User' },
            lift_reason: body.lift_reason,
            created_at: '2026-11-05T08:00:00Z',
            updated_at: '2026-11-06T09:00:00Z',
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    });

    render(
      <MemoryRouter initialEntries={['/admin/notifications?view=suppressions']}>
        <AuthProvider>
          <AppRoutes />
        </AuthProvider>
      </MemoryRouter>,
    );

    const address = await screen.findByText('bounced@example.com');
    const [top, bottom] = screen.getAllByRole('navigation', { name: 'Pagination' });
    expect(top.compareDocumentPosition(address) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(bottom.compareDocumentPosition(address) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    fireEvent.click(within(bottom).getByRole('button', { name: 'Next' }));
    await waitFor(() => expect(top.parentElement).toHaveFocus());

    fireEvent.click(screen.getByRole('button', { name: /^Lift$/i }));
    fireEvent.change(await screen.findByLabelText(/Reason for lifting suppression/i), {
      target: { value: 'Mailbox verified active again' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Confirm lift/i }));

    await waitFor(() => expect(liftPayloads).toHaveLength(1));
    expect(liftPayloads[0]).toEqual({ lift_reason: 'Mailbox verified active again' });
    expect(await screen.findByText(/Lifted suppression for bounced@example.com/i)).toBeInTheDocument();
  });
});
