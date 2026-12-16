import { useEventStream } from '@/hooks/useEventStream';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, useLocation, useNavigate } from 'react-router-dom';
import * as api from '@/lib/api';
import type { EventView } from '@/types/api';
import AdminLayout from './AdminLayout';
import { AdminSidebar } from './AdminSidebar';
import { getEventIdFromLocation, getEventSubNavKey } from './adminNav';

vi.mock('@/hooks/useEventStream', () => ({ useEventStream: vi.fn(), useEventStreamSubscriptions: vi.fn() }));

function renderSidebar(pathname: string) {
  return render(
    <MemoryRouter initialEntries={[pathname]}>
      <AdminSidebar />
    </MemoryRouter>,
  );
}

describe('AdminSidebar active route matching', () => {
  it('lists Topic bank under Reviews', () => {
    renderSidebar('/admin/users');

    const reviews = screen.getByRole('region', { name: 'Reviews' });
    const topicBank = within(reviews).getByRole('link', { name: 'Topic bank' });
    expect(topicBank).toHaveAttribute('href', '/admin/topic-bank');
    expect(topicBank).not.toHaveAttribute('aria-current');
  });

  it.each([
    ['/admin/events', 'Events'],
    ['/admin/events/event-1/edit', 'Events'],
    ['/admin/registrations/registration-1', 'Registrations'],
    ['/admin/submissions/submission-1', 'Speaker proposals'],
    ['/admin/topic-bank', 'Topic bank'],
    ['/admin/users/user-1', 'Users'],
    ['/admin/sponsors', 'Sponsors'],
    ['/admin/resources', 'Manage resources'],
    ['/admin/notifications', 'Email log'],
    ['/admin/chatops', 'ChatOps webhooks'],
    ['/admin/audit-logs', 'Audit log'],
  ])('marks %s as %s', (pathname, label) => {
    renderSidebar(pathname);

    expect(screen.getByRole('link', { name: label })).toHaveAttribute('aria-current', 'page');
    expect(screen.getAllByRole('link').filter((link) => link.hasAttribute('aria-current'))).toHaveLength(1);
  });
});

describe('EventSubNav visibility and active route rules', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it.each([
    ['/admin/events/event-1', '', 'event-1'],
    ['/admin/events/event-1/edit', '', 'event-1'],
    ['/admin/registrations', '?event_id=event-2&status=pending', 'event-2'],
    ['/admin/review', '?event_id=event-3', 'event-3'],
    ['/admin/events/new', '', null],
    ['/admin/users', '', null],
    ['/admin/check-in', '?event_id=event-2&event=ignored', 'event-2'],
    ['/admin/check-in/', '?event_id=%20&event=event-2', 'event-2'],
    ['/admin/review', '?event=event-2', null],
  ])('resolves event scope for %s%s', (pathname, search, expected) => {
    expect(getEventIdFromLocation(pathname, search)).toBe(expected);
  });

  it.each([
    ['/admin/events/event-1', 'event-details'],
    ['/admin/events/event-1/edit', null],
    ['/admin/registrations', 'registrations'],
    ['/admin/check-in', 'check-in'],
    ['/admin/review', 'proposal-review'],
    ['/admin/submissions/submission-1', null],
    ['/admin/notifications/', 'email-log'],
    ['/admin/users', null],
  ] as const)('maps %s to %s', (pathname, expected) => {
    expect(getEventSubNavKey(pathname)).toBe(expected);
  });

  it.each([
    ['/admin/review?event_id=event-2&q=cloud', 'Speaker review queue'],
    ['/admin/check-in?event_id=event-2', 'Check-in'],
    ['/admin/registrations?event_id=event-2&status=registered', 'Registration review queue'],
    ['/admin/notifications?event_id=event-2', 'Email log'],
  ])('shows event context and marks the current destination at %s', async (path, current) => {
    vi.spyOn(api, 'apiFetch').mockResolvedValue({
      id: 'event-2',
      title: 'Cloud Day Đà Nẵng 2026',
    } as EventView);

    render(
      <MemoryRouter initialEntries={[path]}>
        <AdminLayout>
          <p>Admin content</p>
        </AdminLayout>
      </MemoryRouter>,
    );

    const nav = within(screen.getByRole('navigation', { name: 'Event pages' }));
    const links = nav.getAllByRole('link');
    expect(links.filter((link) => link.getAttribute('aria-current') === 'page')).toEqual([
      nav.getByRole('link', { name: current }),
    ]);
    expect(nav.getByRole('link', { name: 'Event details' })).toHaveAttribute('href', '/admin/events/event-2');
    expect(nav.getByRole('link', { name: current })).toHaveAttribute('href', path);
    const sidebar = within(screen.getByRole('complementary', { name: 'Admin navigation' }));
    expect(sidebar.getAllByRole('link', { current: 'location' })).toHaveLength(1);
    expect(sidebar.queryByRole('link', { current: 'page' })).not.toBeInTheDocument();
    if (current === 'Speaker review queue') {
      expect(nav.getByRole('link', { name: 'Registration review queue' })).toHaveAttribute(
        'href', '/admin/registrations?event_id=event-2&status=pending',
      );
    }
    expect(await screen.findByText('Cloud Day Đà Nẵng 2026')).toBeInTheDocument();
  });

  it.each(['?event_id=event-2&event=ignored', '?event_id=%20&event=event-2'])(
    'navigates from a single Event details link and Back with %s',
    async (query) => {
      vi.spyOn(api, 'apiFetch').mockResolvedValue({ id: 'event-2', title: 'Cloud Day' });
      function History() {
        const { pathname, search } = useLocation();
        const navigate = useNavigate();
        return <><output>{pathname}{search}</output><button onClick={() => navigate(-1)}>Back</button></>;
      }
      const user = userEvent.setup();
      render(
        <MemoryRouter initialEntries={[`/admin/check-in${query}`]}>
          <AdminLayout><History /></AdminLayout>
        </MemoryRouter>,
      );
      expect(screen.getAllByRole('link', { name: 'Event details' })).toHaveLength(1);
      await user.click(screen.getByRole('link', { name: 'Event details' }));
      expect(screen.getByRole('status')).toHaveTextContent('/admin/events/event-2');
      expect(screen.queryByRole('navigation', { name: 'Event pages' })).not.toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: 'Back' }));
      expect(await screen.findByText('Cloud Day')).toBeInTheDocument();
      expect(screen.getByRole('status')).toHaveTextContent(`/admin/check-in${query}`);
    },
  );

  it('traps keyboard focus inside Admin menu and returns it on Escape', async () => {
    const user = userEvent.setup();
    render(<MemoryRouter><AdminLayout><p>Admin content</p></AdminLayout></MemoryRouter>);
    const trigger = screen.getByRole('button', { name: 'Admin menu' });
    trigger.focus();
    await user.keyboard('{Enter}');
    const drawer = screen.getByRole('dialog', { name: 'Admin menu' });
    const close = within(drawer).getByRole('button', { name: 'Close panel' });
    close.focus();
    await user.tab();
    expect(within(drawer).getAllByRole('link')[0]).toHaveFocus();
    await user.tab({ shift: true });
    expect(close).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });

  it('does not show event navigation without an event scope', () => {
    render(
      <MemoryRouter initialEntries={['/admin/users']}>
        <AdminLayout>
          <p>Admin content</p>
        </AdminLayout>
      </MemoryRouter>,
    );

    expect(
      screen.queryByRole('navigation', { name: 'Event pages' }),
    ).not.toBeInTheDocument();
  });
});




it('ignores an older event title after the latest navigation refresh resolves', async () => {
  const replies: Array<(event: EventView) => void> = [];
  vi.spyOn(api, 'apiFetch')
    .mockResolvedValueOnce({ id: 'event-2', title: 'Initial event title' })
    .mockImplementation(() => new Promise<EventView>((resolve) => replies.push(resolve)));
  render(
    <MemoryRouter initialEntries={['/admin/check-in?event_id=event-2&mode=scan']}>
      <AdminLayout><p>Admin content</p></AdminLayout>
    </MemoryRouter>,
  );
  await screen.findByText('Initial event title');
  const stream = vi.mocked(useEventStream).mock.calls.filter(([options]) =>
    options.topics.includes('event:event-2:detail')).pop()![0];
  await act(async () => stream.onEvent?.([]));
  await act(async () => stream.onResync?.({ reason: 'reconnected' }));
  expect(replies).toHaveLength(2);
  await act(async () => replies[1]({ id: 'event-2', title: 'Latest event title' } as EventView));
  await act(async () => replies[0]({ id: 'event-2', title: 'Stale event title' } as EventView));
  expect(screen.getByText('Latest event title')).toBeVisible();
  expect(screen.getAllByRole('link', { name: 'Event details' })).toHaveLength(1);
  expect(screen.getAllByRole('link', { name: 'Check-in', current: 'page' })[0]).toHaveAttribute(
    'href', '/admin/check-in?event_id=event-2&mode=scan',
  );
});
