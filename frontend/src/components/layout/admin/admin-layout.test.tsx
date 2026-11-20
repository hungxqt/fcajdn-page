import { afterEach, describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import * as api from '@/lib/api';
import type { EventView } from '@/types/api';
import AdminLayout from './AdminLayout';
import { AdminSidebar } from './AdminSidebar';
import { getEventIdFromLocation, getEventSubNavKey } from './adminNav';

function renderSidebar(pathname: string) {
  return render(
    <MemoryRouter initialEntries={[pathname]}>
      <AdminSidebar />
    </MemoryRouter>,
  );
}

describe('AdminSidebar active route matching', () => {
  it.each([
    ['/admin/events', 'Sự kiện'],
    ['/admin/events/event-1/edit', 'Sự kiện'],
    ['/admin/registrations/registration-1', 'Đăng ký'],
    ['/admin/submissions/submission-1', 'Bài nộp speaker'],
    ['/admin/users/user-1', 'Người dùng'],
    ['/admin/audit-logs', 'Nhật ký kiểm toán'],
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
  ])('resolves event scope for %s%s', (pathname, search, expected) => {
    expect(getEventIdFromLocation(pathname, search)).toBe(expected);
  });

  it.each([
    ['/admin/events/event-1', 'overview'],
    ['/admin/registrations', 'registrations'],
    ['/admin/waitlist', 'waitlist'],
    ['/admin/check-in', 'check-in'],
    ['/admin/review', 'submissions'],
    ['/admin/submissions/submission-1', 'submissions'],
    ['/admin/notifications', 'email'],
    ['/admin/users', null],
  ] as const)('maps %s to %s', (pathname, expected) => {
    expect(getEventSubNavKey(pathname)).toBe(expected);
  });

  it('shows the event navigation for an event_id query and preserves current filters', async () => {
    vi.spyOn(api, 'apiFetch').mockResolvedValue({
      id: 'event-2',
      title: 'Cloud Day Đà Nẵng 2026',
    } as EventView);

    render(
      <MemoryRouter initialEntries={['/admin/review?event_id=event-2&q=cloud']}>
        <AdminLayout>
          <p>Nội dung quản trị</p>
        </AdminLayout>
      </MemoryRouter>,
    );

    expect(screen.getByRole('navigation', { name: 'Điều hướng sự kiện quản trị' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Xem thêm mục điều hướng sự kiện' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Submissions' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('link', { name: 'Hàng chờ duyệt' })).toHaveAttribute(
      'href',
      '/admin/registrations?event_id=event-2&q=cloud&status=pending',
    );
    expect(screen.getByRole('link', { name: 'Submissions' })).toHaveAttribute(
      'href',
      '/admin/review?event_id=event-2&q=cloud',
    );
    await waitFor(() => expect(screen.getByText('Cloud Day Đà Nẵng 2026')).toBeInTheDocument());
  });

  it('does not show event navigation without an event scope', () => {
    render(
      <MemoryRouter initialEntries={['/admin/users']}>
        <AdminLayout>
          <p>Nội dung quản trị</p>
        </AdminLayout>
      </MemoryRouter>,
    );

    expect(
      screen.queryByRole('navigation', { name: 'Điều hướng sự kiện quản trị' }),
    ).not.toBeInTheDocument();
  });
});
