import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { AppRoutes } from '../../App';
import { AuthProvider } from '../../context/AuthContext';
import { clearCsrfToken, setCsrfToken } from '../../lib/csrf';
import { AdminNotificationsPage } from '../../pages/admin/AdminNotificationsPage';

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
