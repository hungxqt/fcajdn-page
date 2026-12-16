import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, useNavigate } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import type { AdminEmailView } from '../../types/api';
import { AdminNotificationsPage } from './AdminNotificationsPage';

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

it('bounds desktop event titles to two lines and keeps the full title on the link', async () => {
  const title = 'Cloud Community Day in Da Nang with hands-on Kubernetes workshops';
  const row: AdminEmailView = {
    id: 'email-1', notification_type: 'event_published', status: 'sent',
    recipient_email: 'm***@example.test', attempts: 1, last_error_code: null, last_error: null,
    event: { id: 'event-1', title }, created_at: '2026-12-01T00:00:00Z',
    sent_at: '2026-12-01T00:01:00Z', failed_at: null, skipped_reason: null,
  };
  vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(JSON.stringify({
    data: [row], meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
  }), { headers: { 'Content-Type': 'application/json' } }));
  render(<MemoryRouter><AdminNotificationsPage /></MemoryRouter>);

  const link = await screen.findByRole('link', { name: title });
  expect(link).toHaveAttribute('href', '/admin/events/event-1');
  expect(link).toHaveAttribute('title', title);
  expect(link).toHaveClass('line-clamp-2', 'max-w-64');
  expect(screen.getByRole('columnheader', { name: 'Event' })).toHaveClass('min-w-40');
});

it('renders compact mobile cards with an inline disclosure and a small Resend on the same row', async () => {
  vi.stubGlobal('matchMedia', vi.fn((query: string) => ({
    matches: query === '(max-width: 1023px)', addEventListener: vi.fn(), removeEventListener: vi.fn(),
  })));
  const row: AdminEmailView = {
    id: 'email-2', notification_type: 'event_published', status: 'failed',
    recipient_email: 'a***@example.test', attempts: 3, last_error_code: 'smtp_timeout', last_error: 'Timed out',
    event: { id: 'event-1', title: 'Cloud Day' }, created_at: '2026-12-01T00:00:00Z',
    sent_at: null, failed_at: '2026-12-01T00:01:00Z', skipped_reason: null,
  };
  vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(JSON.stringify({
    data: [row], meta: { page: 1, page_size: 20, total_items: 1, total_pages: 1 },
  }), { headers: { 'Content-Type': 'application/json' } }));
  render(<MemoryRouter><AdminNotificationsPage /></MemoryRouter>);

  const card = await screen.findByRole('article');
  const email = within(card).getByRole('heading', { name: row.recipient_email });
  expect(email).toHaveClass('truncate');
  expect(email.parentElement).toContainElement(within(card).getByText('failed'));
  expect(within(card).getByText(/· Attempts: 3$/)).toHaveClass('text-text-muted', 'truncate');
  const summary = within(card).getByText('More details');
  expect(summary.tagName).toBe('SUMMARY');
  expect(summary).toHaveClass('min-h-11');
  const resend = within(card).getByRole('button', { name: 'Resend' });
  expect(resend).toHaveClass('min-h-11', 'shrink-0');
  expect(resend.parentElement).toContainElement(summary);
  expect(within(card).getByText('smtp_timeout: Timed out')).not.toBeVisible();
  vi.unstubAllGlobals();
});

function BackButton() {
  const navigate = useNavigate();
  return <button type="button" onClick={() => navigate(-1)}>Back</button>;
}

it('keeps the remaining email filter when clearing either filter and restores both on Back', async () => {
  const queries: URLSearchParams[] = [];
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
    const url = new URL(String(input), 'http://localhost');
    if (url.pathname.endsWith('/email-notifications')) queries.push(url.searchParams);
    return Response.json({ data: [], meta: { page: 1, page_size: 20, total_items: 0, total_pages: 1 } });
  });
  const route = '/admin/notifications?event_id=event%20%26%20test&notification_type=event_published';
  render(<MemoryRouter initialEntries={[route]}><AdminNotificationsPage /><BackButton /></MemoryRouter>);
  const type = screen.getByRole('combobox', { name: 'Filter by notification type' });
  expect(type).toHaveValue('event_published');
  await waitFor(() => expect(queries[0]?.get('notification_type')).toBe('event_published'));
  expect(queries[0]?.get('event_id')).toBe('event & test');
  fireEvent.change(type, { target: { value: '' } });
  await waitFor(() => expect(queries).toHaveLength(2));
  expect(queries[1]?.get('event_id')).toBe('event & test');
  expect(queries[1]?.has('notification_type')).toBe(false);

  fireEvent.click(screen.getByRole('button', { name: 'Back' }));
  await waitFor(() => expect(type).toHaveValue('event_published'));
  fireEvent.click(screen.getByRole('button', { name: /Clear event filter/ }));
  await waitFor(() => expect(queries).toHaveLength(4));
  expect(queries[3]?.has('event_id')).toBe(false);
  expect(queries[3]?.get('notification_type')).toBe('event_published');

  fireEvent.click(screen.getByRole('button', { name: 'Back' }));
  expect(await screen.findByRole('button', { name: /Clear event filter/ })).toBeInTheDocument();
  expect(type).toHaveValue('event_published');
});
